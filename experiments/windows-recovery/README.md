# PDF edit recovery on Windows

[tools/recovery](../../tools/recovery) edits generated PDFs in the real app while it plays another program that changes the file. It checks what is on disk afterwards. The Linux cases are in [conflict.py](../desktop-comments/apocheck/cases/conflict.py).

```powershell
cargo build --release --locked --manifest-path tools\recovery\Cargo.toml --target-dir .local\recovery-target
.local\recovery-target\release\apo-recovery.exe --exe PATH\Apochromatic.exe --out .local\recovery\NEW-FOLDER
```

This shows nothing: the app runs on a desktop of its own, which ends with the driver. `--visible` uses the screen instead. Agree a time first, as the app's windows may take the focus, and keep the pointer off them. `--renderer cpu|wgpu`, `--only CASE,CASE` and `--rounds N` (for the race, 6 by default) narrow a run. Each `--out` folder is for one run and keeps the PDFs, pictures and `startup-*.log`.

Input is posted to windows of processes the driver started. It does not touch the mouse, the keyboard, the clipboard or another process. Shortcuts are bound to function keys in a profile made for each case, as a posted message cannot hold Ctrl.

| Case | What it does |
| --- | --- |
| `control`, `touched` | No other program, then only a new file time: saved in place |
| `same-length-first`, `same-length-later` | An edit in place that keeps length and time, before the first edit and after two saves |
| `replaced-while-saving` | Another version is renamed over the PDF while an autosave is staged. The output says how often that came before the app's own rename |
| `held-exclusive`, `held-for-reading` | The PDF is open elsewhere: error, Close, Cancel, then saving with the next edit and with Close |
| `close`, `copy`, `copy-in-window` | Close, Quit and Cancel over a conflict; a copy with every kind of edit under a free name; going on in the copy |
| `draft`, `local` | A comment being typed when the conflict comes; comments kept outside the PDF |
| `checks-can-fail`, `run-can-fail` | Damaged results, and an outside edit that never came, have to be noticed |

lopdf and hayro-syntax both read each result and have to agree. Windows' own PDF reader draws the pages for comparison. Windows' text recognition reads the app's window, so an English recognizer has to be installed.

On Windows the app reads the whole PDF on opening. A change by another program before the first edit therefore does not refuse the edit, as on Linux, but shows on saving.

`replaced-while-saving` fails when the app wrote over the outside version. The app used to check the PDF a last time and then rename its own over it, which lost a replacement between the two without a notice. On Windows it now keeps what it replaces and puts another version back (`swap.rs` in apochromatic-store), so any loss is a new problem. In the short time until that is done the outside version has another name in the same folder.

Now and then the app does not react to its first shortcut after opening. The driver then presses it once more and says so. The reason is not known.
