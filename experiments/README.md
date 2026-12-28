# Apochromatic experiments

Use Python 3.10+ and [lab.py](lab.py) from a Git checkout. No packages or server.
The checkout must support hard links for concurrent writes.
`python3 experiments/lab.py` shows five open ideas. Search before repeating a trial.
On Windows write `python`, as `python3` may only open the Microsoft Store.

```sh
python3 experiments/lab.py find jp2
python3 experiments/lab.py show jp2-preview
python3 experiments/lab.py idea jp2-tiles "Can visible tiles cut peak RSS without delaying first paint?" --from jp2-preview
python3 experiments/lab.py test jp2-tiles "image crate tests" -- cargo test -q -p apochromatic-image
python3 experiments/lab.py result jp2-tiles mixed "Faster first paint, more RAM" -s "warm first picture 95 to 82 ms" -f "JP2 4/4 pixel checks" -r "peak RSS 60 to 69 MiB" -t "Linux, 10 paired opens, image suite passed"
python3 experiments/lab.py check
```

These are sample commands with fictional measurements. Use a short unique topic per approach. Omit
`--from` for an independent idea. Record every attempt, including reversions,
failed tests and inconclusive trials. Append corrections with another `result`.
Choose `keep`, `drop`, `mixed`, `failed` or `blocked`. Any result closes the
proposal in `ideas`. Use `find` for all outcomes and `-n N` for more history.

- **Speed** (`-s`) — measure first visible content and sharp output separately.
  Separate cold starts, warm opens and component timings.
- **Formats** (`-f`) — name formats gained or lost, fixtures passed/attempted,
  fidelity checks and damaged-file handling. A detected extension alone proves little.
- **Resources** (`-r`) — report peak or retained memory and CPU time with units
  and sampling window. Omitted axes say `unmeasured`.
- **Tests** (`-t`) — summarize checks and failures. Include baseline, candidate,
  hardware, input size, repetitions and replay steps here or in a report linked
  with `-e`. See [preview methods](../docs/PREVIEW-PERFORMANCE.md) and
  [Windows checks](https://github.com/ajhcs/Apochromatic/blob/a017e1d3537a3800e1b529d66773b72dcb887979/docs/WINDOWS-PERFORMANCE.md).

`test` runs a command once and passes through its output and exit status.
Only the safe label, exit code, wall time and metadata enter Git. That elapsed
time covers the command. Use the benchmark's own app timings. For manual tests
or existing suites, summarize all checks in `-t` and link the detailed evidence.
Keep private data, raw logs and binaries outside Git.

Each submission adds a JSON file under [ledger/](ledger/). Include only your new
paths with the change, even when discarding a prototype. Git shares them when
branches merge. The tool never stages or pushes. `at` is UTC recording time.
`rev` records HEAD at invocation and marks tracked edits with `-dirty`. Identify
uncommitted variants and separate binaries in your evidence. Records marked
`prior` summarize earlier local studies. Their report hashes identify the
untracked originals, which may be absent from other checkouts.


## Desktop experiments

- [Desktop comment checks](desktop-comments/README.md) exercise the PDF review tools in an isolated Linux window with generated pages.
- [Link layout](link-layout/README.md) compares Linux startup code placement on the same compiler inputs.
