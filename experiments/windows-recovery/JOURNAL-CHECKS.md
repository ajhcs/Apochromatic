# When the recovery note cannot be written

These checks are proposed for Windows at `5ac7dbb`. The earlier [crash tests](README.md) exercised moves and a held staged file. They do not force a failure inside the journal write. The cases below come from code review and need native Windows results.

## A writable PDF with an unavailable recovery folder

[Original::exchange](../../crates/apochromatic-store/src/atomic.rs) discards errors from `Entry::new` and proceeds. [swap](../../crates/apochromatic-store/src/swap.rs) moves the existing PDF to another name before putting the new version in its place. Termination between those moves can leave the normal name empty and no record for startup to follow.

In [journal_test.rs](../../crates/apochromatic-store/src/journal_test.rs), give `use_folder` the path of a regular file in an isolated test profile. Keep the PDF folder writable. Initialize `Original` with the bytes that were read. Also inject initial note write and sync failures. Confirm the control can reach the first move. Stop the child there, restart with a working journal folder, and inspect the original name and all siblings.

A safe save must preserve the original under its name if recovery cannot be guaranteed. Verify a useful save failure, the draft still present, Save a Copy during the failure, and a successful retry after repair. Reopen each outcome in another reader.

## A held, refused edit

In [Entry::finish](../../crates/apochromatic-store/src/journal.rs), recording a refusal truncates the only note before writing its replacement. A failed write removes the note, and startup skips a truncated note it cannot parse. The existing held-file case lets that update complete.

Hold the staged file beyond the deletion retry. Interrupt or fail the refusal update around truncation, writing and syncing. Include a competing PDF, a destination back at the original bytes and a pre-existing recovered copy. Release the lock, restart twice, and check all versions by content. A refused edit must never be installed over the PDF. A complete stranded edit belongs in a separate file with a free name. After recovery there should be no orphaned temporary files, duplicate copies or pending notes.

Retain the successful early-crash cases too. Identify the precise interruption reached and distinguish a simulated write error from a process termination. Record the controls and final results under `windows-journal-io` in the experiment ledger.
