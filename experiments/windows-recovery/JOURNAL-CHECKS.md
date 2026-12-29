# Windows checks for an interrupted recovery note

At `5ac7dbb` an unavailable recovery folder could leave the PDF without a name after a crash. A failed rewrite of a refused save could also destroy the only record of a stranded edit. The cases below exercise the new behavior. Run them on Windows with generated documents in fresh test profiles. A Linux cross-check only verifies compilation.

## Run the checks

```powershell
cargo test --locked -p apochromatic-store
cargo test --locked -p apochromatic-pdf --test interrupted_save
cargo test --locked --release -p apochromatic-store --lib journal::tests::cost_of_saves -- --ignored --nocapture
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --no-fail-fast
cargo build --release --locked -p apochromatic --bin Apochromatic
cargo build --release --locked --manifest-path tools\recovery\Cargo.toml --target-dir .local\recovery-target
.local\recovery-target\release\apo-recovery.exe --exe target\release\Apochromatic.exe --out .local\recovery\NEW-FOLDER
```

Use the actual app output path if the build uses a different target directory. The [desktop driver](README.md) defaults to a private desktop. Run all 19 cases on each renderer, including the crash rounds. Record the revision, binary hashes, actual adapters, DPI, counts, skipped checks and any leftover siblings or notes. Use a new output folder for each run. Record the results under `windows-journal-io` in the [experiment ledger](../README.md).

## A writable PDF with an unavailable recovery folder

The [store tests](../../crates/apochromatic-store/src/journal_test.rs) block the recovery directory with a file and inject write and sync failures. [Saving](../../crates/apochromatic-store/src/atomic.rs) must stop before staging the edit or moving the original. After repair the same draft must save.

The desktop cases `journal-retry` and `journal-copy` check that the notice explains the failure, version history contains the original bytes and Close offers both ways to keep the edit. Retry after repair should save once. Save a Copy must succeed with the folder still blocked. Both cases check the saved PDF with independent readers and compare the original with the expected bytes.

## A held, refused edit

[The note](../../crates/apochromatic-store/src/journal.rs) defaults to keeping a stranded edit separately. Only the complete pending marker permits finishing a save in place. The refusal path removes the marker's final byte or changes that byte if shortening fails. It keeps the rest of the note intact. Older notes remain readable.

The store tests hold the staged file through cleanup and stop a child at each refusal step. They also inject failure when shortening or syncing the marker. They restore the original bytes in some cases, reserve a recovered filename and restart twice. A refused edit belongs in a distinct free name. Repeated recovery must leave no extra copies. A failure of both ways to mark a refusal together with an undeletable stage remains an uncertain outcome. The app warns that restart may finish that save.

## Temporary names

The tests place a one-byte file under a prospective temporary name, both before choosing names and after writing the note. The first save must choose another set. The second must abandon the note if exclusive creation fails. Restarting must preserve the unrelated file in both cases.

The note starts unclaimed. The save creates an empty file with the temporary attribute, records ownership in the note and syncs it before writing PDF data. Check the child-process tests that stop after another program creates an empty file or writes one byte, before our exclusive create. Both files must survive two restarts. Also stop just after our own exclusive create. Only an empty temporary file at that reserved name can be removed at this step. Confirm the finished PDF has no temporary attribute.

Measure the extra note sync on the same Windows machine as the control. Check a volume that lacks temporary attributes if available. Such a volume could leave an empty file after a crash at creation or refuse a save if it cannot update the attribute. An unrelated empty file with that exact attribute and randomized name is indistinguishable during this interval.

## Validation so far

At `3fbd4de`, strict Clippy for all targets passed on the storage crate and driver with Rust 1.98.1 targeting `x86_64-pc-windows-msvc` from Linux. The app's shared Retry and Save a Copy paths passed on Linux after failed PDF and recovery-note syncs. See [Linux results](../pdf-last-check/README.md). This revision still needs the native Windows checks above. In particular, verify clearing the [temporary attribute](https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants) and deleting the correct empty file by [its open handle](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-setfileinformationbyhandle) on supported volumes.
