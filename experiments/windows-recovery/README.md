# PDF edit recovery on Windows

[tools/recovery](../../tools/recovery) edits generated PDFs in the real app while it plays another program that changes the file. It checks what is on disk afterwards. The Linux cases are in [conflict.py](../desktop-comments/apocheck/cases/conflict.py).

On pull requests from `release/*` branches, the `windows-recovery` CI job runs the driver against the executable and DLLs from the Windows packaging job. Check the adapter in the log before counting a hardware GPU run. Failed runs keep screenshots and startup logs for seven days. To run locally, use a new output directory each time.

The cases use a 1060 × 760 window at 96 DPI. A private desktop can have a smaller work area, as on GitHub's Windows runner. The driver requests the full window, checks its client dimensions and captures it directly with `PrintWindow`. A visible run still requires enough room on the screen.

Windows OCR sometimes reads the blinking caret as a letter. For comment input only, the driver first reads the original frame. If the words are missing, it removes the narrow caret from a copy and reads the input line at a larger size. The [two original captures](controls) from [the first full run](https://github.com/ajhcs/Apochromatic/actions/runs/52642743779/job/162919865904) serve as controls. Each must contain its own phrase and reject the other one. Button labels and save notices always use the original pixels.

On Microsoft's Basic Render Driver (WARP), individual frames in that run took 450–700 ms. The driver allows 20 seconds for dialogs and tool changes, waits for form and page edits to settle, and keeps Ctrl held while the app receives a stalled shortcut. It queues a checkbox click and the next draft together to get both to the app before autosave.

For `second-notice`, opening a second comment card took 13.4 seconds on WARP. The driver uses a single checkbox click for that edit on WARP and a second comment elsewhere. Both must trigger the same failed save. The edit must still arrive within eight seconds and the notice must still be on screen at 12 seconds.

```powershell
cargo build --release --locked --manifest-path tools\recovery\Cargo.toml --target-dir .local\recovery-target
.local\recovery-target\release\apo-recovery.exe --exe PATH\Apochromatic.exe --out .local\recovery\NEW-FOLDER
```

This shows nothing: the app runs on a desktop of its own, which ends with the driver. `--visible` uses the screen instead: the windows come one after another to the middle of the main display, and the run stops at the first case that fails. Agree a time first, as the app's windows may take the focus. Until the run ends, keep the pointer off them and do not type. Ctrl+C ends the driver and the app it started. `--renderer cpu|wgpu`, `--only CASE,CASE` and `--rounds N` (for `replaced-while-saving` and `crash-while-saving`, 6 by default) narrow a run. Each `--out` folder is for one run and keeps the PDFs, pictures and `startup-*.log`.

Input is posted to windows of processes the driver started. It does not touch the mouse, the keyboard, the clipboard or another process. Shortcuts are bound to function keys in a profile made for each case, as a posted message cannot hold Ctrl. For each key and click the driver joins the input state of the app's thread for a moment and clears the modifiers there, or marks Ctrl as held for Ctrl+Enter. No other program sees that.

| Case | What it does |
| --- | --- |
| `control`, `touched` | No other program, then only a new file time: saved in place |
| `same-length-first`, `same-length-later` | An edit in place that keeps length and time, before the first edit and after two saves |
| `replaced-while-saving` | Another version is renamed over the PDF while an autosave is staged. The output says how often that came before the app's own rename |
| `held-exclusive`, `held-for-reading` | The PDF is open elsewhere: error, Close, Cancel, then saving with the next edit and with Close |
| `journal-retry`, `journal-copy` | A file blocks the recovery folder. Retry after repair saves the draft into the PDF. Save a Copy works while the folder is still blocked and leaves the original unchanged. |
| `close`, `copy`, `copy-in-window` | Close, Quit and Cancel over a conflict; a copy with every kind of edit under a free name; going on in the copy |
| `draft`, `local` | A comment being typed when the conflict comes; comments kept outside the PDF |
| `save-in-a-stall` | Ctrl+Enter in an empty card, with the text on screen, and with text the app gets in one go with it, as after a stall |
| `second-notice` | A save fails twice within ten seconds: the second message has to stay for its own ten |
| `crash-while-saving` | The app is ended at varying moments of a save, in some rounds with another version there, and started again with or without the PDF |
| `checks-can-fail`, `run-can-fail` | Damaged results, and an outside edit that never came, have to be noticed |

lopdf and hayro-syntax both read each result and have to agree. Windows' own PDF reader draws the pages for comparison. Windows' text recognition reads the app's window, so an English recognizer has to be installed.

Use `--only journal-retry,journal-copy` for the [unavailable journal checks](JOURNAL-CHECKS.md). Each case blocks only the `saving` directory in its own profile. It verifies that version history contains the original bytes before checking the choices on Close. The interrupted refusal and failed sync cases need the store tests.

On Windows the app reads the whole PDF on opening. A change by another program before the first edit therefore does not refuse the edit, as on Linux, but shows on saving.

`replaced-while-saving` fails when the app wrote over the outside version. The app used to check the PDF a last time and then rename its own over it, which lost a replacement between the two without a notice. On Windows it now keeps what it replaces and puts another version back (`swap.rs` in apochromatic-store), so any loss is a new problem. In the short time until that is done the outside version has another name in the same folder.

`crash-while-saving` ends the app when its staged file appears, a little later, or once the PDF has no file under its name, which it has to have again after the next start. The output says what each end left behind. The next start has to remove or use every staged file, and an edit that was on disk in full has to be in the PDF, or beside it if another program changed the PDF.

"Could not save" was missing at times in `held-for-reading`, and so was the hint after a later F6. The timer of an earlier message with the same words took down the new one. `second-notice` shows this every time in a build without the fix. If a text comes only after a paint or a pointer move, the driver prints `LATE` and the case still fails.

Now and then the app did not react to its very first shortcut after opening. The driver then presses it once more and says so. A key held on the real keyboard is the likely reason, as the app saw it too: a Ctrl key pressed elsewhere made clicks here Ctrl+clicks. The driver now clears that for each key and click, and the first shortcut has not failed since.
