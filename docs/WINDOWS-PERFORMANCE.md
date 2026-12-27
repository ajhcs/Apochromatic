# Windows validation for adaptive rendering

Compare the full viewer with the previous main build on the same Windows machine. The GPU access check is Linux-only. On Windows, look for delayed driver initialization, correct rendering during the switch to hardware, and memory returned after shrinking or closing a large window. The Linux memory numbers are not Windows acceptance thresholds.

## Build the comparison

Start in the root of the candidate checkout. Use a fresh PowerShell session, the [Windows build prerequisites](WINDOWS-DEV.md). Use the same Rust toolchain, Clang, DLLs and power mode for both builds. If using checkout-local Clang, set `LIBCLANG_PATH` and the header path as described in the setup guide so the baseline can find them too.

| Revision | Purpose |
|---|---|
| `40ee6b9e1fa0ab2677f192df8097e3973cab3dc0` | Previous main, before all changes |
| `247442e` | Optional second baseline with the Rust, image, CSV and full LTO changes |
| `07cbc12` | Adaptive renderer and buffer reclamation |
| `perf/adaptive-rendering` | Candidate including Linux hardware detection |

Use a new sibling worktree for the baseline and separate output directories. The commands assume the default x64 MSVC target. If Cargo prints a different executable path, use the printed path.

```powershell
$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
$id = [guid]::NewGuid().ToString('N').Substring(0, 8)
$out = Join-Path $root ".local\perf-$id"
$old = Join-Path (Split-Path -Parent $root) "apo-baseline-$id"
New-Item -ItemType Directory -Path $out | Out-Null
git rev-parse HEAD
rustc -Vv
Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion
git worktree add --detach $old 40ee6b9e1fa0ab2677f192df8097e3973cab3dc0
if ($LASTEXITCODE) { throw 'Baseline checkout failed' }
$env:CARGO_TARGET_DIR = Join-Path $out 'baseline'
& "$old\scripts\windows-dev.ps1" Build -Release
$before = Join-Path $env:CARGO_TARGET_DIR 'release\Apochromatic.exe'
$env:CARGO_TARGET_DIR = Join-Path $out 'candidate'
.\scripts\windows-dev.ps1 Test
.\scripts\windows-dev.ps1 Build -Release
$after = Join-Path $env:CARGO_TARGET_DIR 'release\Apochromatic.exe'
Get-FileHash -Path $before, $after
```

## Generate the same 4,097-row scroll fixture

Run in the same PowerShell session. The generator writes UTF-8 with LF line endings and checks the benchmark hash.

```powershell
$sheet = Join-Path $out 'short.csv'
$rows = 0..4096 | ForEach-Object {
    "$_,Station $($_ % 71),section-$($_ % 27),$(1234567 * $_ % 100000),mV,$([char]0x394)$($_ % 21),$(if ($_ % 5) { 'Y' }),$('log' * ($_ % 7))"
}
[IO.File]::WriteAllText($sheet, $rows -join "`n")
$hash = '689017d1be6d1b7a8bedcf87b3b8050706fa76c15c468b7e2ad4ba9911a8c75b'
if ((Get-FileHash $sheet).Hash -ne $hash) { throw 'CSV verification failed' }
```

## Measure painting, launches and memory

`tools/bench` measures all three on a desktop of its own that is never shown, so nobody has to leave the computer alone. It does not touch the mouse, the keyboard or any viewer it did not start. Every run has settings, caches and an instance name of its own. Its workspace is separate from the app's.

```powershell
cargo build --release --locked --manifest-path tools\bench\Cargo.toml --target-dir (Join-Path $out 'bench')
$bench = Join-Path $out 'bench\release\apo-bench.exe'
$pdf = Join-Path $root 'crates\apochromatic\assets\Markup playground.pdf'
$png = Join-Path $root 'docs\screenshots\book-dark.png'
$builds = '--build', "before=$before", '--build', "after=$after"
$files = '--file', $sheet, '--file', $pdf, '--file', $png
& $bench paint @builds @files --out "$out\paint"
& $bench launch @builds --file none @files --out "$out\launch"
& $bench steps @builds @files --out "$out\steps"
```

| Command | What it gives |
| --- | --- |
| `paint` | Milliseconds for each frame while a document scrolls, drawn on the CPU, by default at 3840 × 2160 on processors 16 to 19 |
| `launch` | Time and CPU time to the first picture, then private working set, total and peak working set and commit, all from the same launch |
| `steps` | What one process holds after each document is opened and closed, and in the tray |

By default the runs are for checking a change. The builds take turns, and a case ends after three to six rounds, once the 95 % interval of the ratio between the builds is within 3 % either way. A `~` marks a difference that may be none. Waits end when the viewer is idle or its memory is flat. Before a release, add `--full` for eight rounds and fixed waits. A run that shared the computer with a compiler is reported as disturbed; `--when-quiet` holds runs back instead. `paint --shot` has the app paint its whole window for the picture, so it shows how a document looks and hides what scrolling painted wrongly. The tests of `vendor/iced_tiny_skia` compare the two.

A flat stretch of memory does not mean that all of it is back. A closed document is freed in steps, and stays flat for up to 4 s at several times what is left in the end. `steps` therefore looks no earlier than 16 s after a close, and waits 20 s with `--full`. After a launch, at least 2 s and 1 s of flat memory agreed with a wait of 30 s in 46 of 48 recordings; the other two were 4 % and 7 % too high, as with a wait of 8 s. Every run is recorded in `histories.csv`; to check another rule, record with `--wait 30` and replay it with `apo-bench settle`.

Record the numbers above for each document. Report private working set separately from total working set. The launch CPU interval ends at first picture on Windows. The earlier Linux launch benchmark used a full second.

## Check the GPU under load

Use a visible development viewer with a fresh profile for each run. The example launches one candidate. Use a unique label each time. Exit the test process, including its tray icon if present, before measuring the next configuration. Use copies of documents for editing tests.

```powershell
$exe = $after
$label = 'candidate-auto-1'
$env:ICED_BACKEND = $null
$profileDir = Join-Path $out $label
New-Item -ItemType Directory -Path $profileDir | Out-Null
$previous = @{}
foreach ($key in 'APPDATA','LOCALAPPDATA','USERNAME','APOCHROMATIC_STARTUP') {
    $previous[$key] = [Environment]::GetEnvironmentVariable($key)
}
try {
    $env:APPDATA = $profileDir
    $env:LOCALAPPDATA = $profileDir
    $env:USERNAME = "apo-$id-$label"
    $env:APOCHROMATIC_STARTUP = [string]([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() * 1000)
    $viewer = Start-Process -FilePath $exe -ArgumentList ('"' + $sheet + '"') -PassThru -RedirectStandardError "$profileDir\startup.log"
} finally {
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previous[$key])
    }
}
Get-Process -Id $viewer.Id | Select-Object Id, CPU, WorkingSet64, PeakWorkingSet64, PrivateMemorySize64
```

1. Compare the baseline and candidate on automatic selection, then the candidate with `$env:ICED_BACKEND = 'tiny-skia'` and `'wgpu'` as separate controls. Rotate their order across six rounds. Set the backend before launching. The automatic run is the primary measurement.
2. Record screen resolution, DPI scale and actual client size in physical pixels. Aim for 5120 × 2880. If unavailable, report the largest size you can test. Scroll the CSV down by 100 wheel steps in one second, targeting only the test viewer. Identify manual or approximate input in the report. Sample process CPU seconds and working set just before input, after one second of settling and again after five seconds. Subtract the starting CPU reading and multiply by 1,000 for CPU milliseconds.
3. Shrink the same window, wait 12 seconds and measure again. Open two document windows of different sizes, alternate scrolling them and close the large one. Check that the small one remains readable and responsive. Repeat zooming the PDF and PNG and compare screenshots at the same zoom and scroll position. Record any drift, blank frames, missing images, flicker, crashes or unusual memory retention.
4. Inspect `startup.log` for `software compositor`, `requesting hardware acceleration`, `adapter found` and `switched to hardware acceleration`. Identify the selected adapter and backend. The candidate requests acceleration after one software presentation of at least 8 ms while the user scrolls or zooms, and otherwise after four in a row with gaps no longer than 80 ms. Presentations that change nothing are not counted. Software frames keep to the display's refresh rate, so many more than that each second are a defect. Fast or static windows can stay on the CPU. A forced wgpu launch tests adapter availability separately from automatic handoff.

Return the tested commit IDs, Windows build, CPU, GPU and driver, display settings, raw measurements and medians by configuration, relevant log lines, screenshots and any failures. Keep test outputs outside tracked files. Once the baseline is no longer needed, verify it is clean with `git -C $old status --short` and remove only that worktree with `git worktree remove -- $old` from the candidate directory. Close the dedicated PowerShell session to discard its process-local environment.
