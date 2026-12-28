# Group startup code at link time

This Linux x86-64 experiment tests whether putting functions used during launch near one another can reduce executable pages resident in memory. It builds a separate native viewer whose functions are in a different order. The application does no profiling on the user's machine. No packaging workflow changes.

The [Chromium orderfile approach](https://chromium.googlesource.com/chromium/src/%2B/lkgr/docs/orderfile.md) and [LLVM's function order documentation](https://llvm.org/docs/CommandGuide/llvm-profdata.html#profdata-order) explain this technique. The [QEMU user-mode emulator](https://www.qemu.org/docs/master/user/main.html) provides the instruction trace here, so the original build needs no source instrumentation. Run all speed and memory comparisons natively.

## Requirements

Use the project build environment with Rust's LLD linker, a current Python 3.10+ with `tarfile.data_filter`, Xvfb, and user-mode `qemu-x86_64` or `qemu-x86_64-static`. The example generator [scripts/make-samples.py](../../scripts/make-samples.py) uses NumPy, Pillow, python-pptx, python-docx and openpyxl. Use `--sample-python PATH` for an interpreter with those dependencies and `--qemu PATH` for another local copy of the emulator. Use a short private temporary directory for X11 and the viewer's local socket. Keep several GiB of disposable storage available for link inputs, their extraction, profiles and samples.

Use only a trusted local build. The linker archive contains the compiler's inputs and command line. Keep it, the map, traces and symbol order private. Ship only a reviewed and separately verified application binary if the project adopts this experiment.

## Reproduce

From a clean checkout, choose an unused ledger topic. Run the following with your usual build limits. Give the compiler a private disposable directory under `TMPDIR`.

```sh
topic=local-code-layout
python3 -B experiments/lab.py find code-working-set
python3 -B experiments/lab.py idea "$topic" "Does function ordering help on this build?" --from code-working-set

work=$(mktemp -d "${TMPDIR:?}/apo-order.XXXXXXXX")
app="${CARGO_TARGET_DIR:-target}/release/Apochromatic"
tool=experiments/link-layout/layout.py

python3 -B experiments/lab.py test "$topic" "Check ordering helpers" -- \
  python3 -B experiments/link-layout/test_layout.py
python3 -B experiments/lab.py test "$topic" "Capture native release link inputs" -- \
  cargo rustc --locked --release -p apochromatic --bin Apochromatic -- \
  -C "link-arg=-Wl,--reproduce=$work/link.tar,--no-demangle,-Map=$work/link.map"
python3 -B experiments/lab.py test "$topic" "Profile generated samples" -- \
  xvfb-run -a -s "-screen 0 1440x1000x24 -nolisten tcp" \
  python3 -B "$tool" profile "$app" "$work/link.map" "$work/profile"
python3 -B experiments/lab.py test "$topic" "Verify baseline replay and relink" -- \
  python3 -B "$tool" link "$app" "$work/link.tar" "$work/profile" "$work/ordered"
```

The capture adds LLD diagnostics to the ordinary release link. A build with custom linker settings may need `--linker PATH` on the last command. If the map and archive already exist from the exact build, reuse them. A Cargo cache hit can skip the link and leave these files absent. Use a fresh work directory with a distinct link argument for a new capture.

Training uses the welcome window, repository samples, a generated multilingual text, the bundled playground PDF and a project screenshot. The tool accepts no external document paths. Each launch uses fresh settings and the CPU renderer. It finds the image's load address in the child process maps and matches guest instruction addresses to named ELF input sections. For each sample, most of the repeated runs must reach a function for it to count. The default is three runs. `--runs 1` is a faster exploratory check. The earliest matching scenario determines the group. Original section addresses break ties.

An order file is specific to one build. Scheduling, the host font environment and the compiler can change the traces. Reusing a recorded order on the exact same linker inputs lets you check repeatability. The script verifies the baseline and order hashes, then reproduces the original link byte-for-byte before attempting a different order. Two links using the same order must produce identical bytes. It also checks that the version stays the same. It refuses to replace an existing candidate.

## Evaluate

Run both binaries on the same held-out inputs with the same settings and display. Alternate launch order. Measure elapsed time to visible content, CPU time, RSS, and the executable portion of RSS. Compare rendered pixels and check scrolling, zoom, text edits and searches. Check every supported backend on the relevant machines before making a distribution decision. Compare library requirements with `readelf -dV` on both executables. A newer build host can raise the minimum version of glibc even in a normal build. Keep the usual build available.

Record the speed, formats, resource use, test limitations and failures with `python3 -B experiments/lab.py result`. Remove the disposable files using the applicable workspace cleanup procedure after recording the evidence.
