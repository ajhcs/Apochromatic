# Windows validation for adaptive rendering

Compare the full viewer with the previous main build on the same Windows machine. The GPU access check is Linux-only. On Windows, look for delayed driver initialization, correct rendering during the switch to hardware, and memory returned after shrinking or closing a large window. The Linux memory numbers are not Windows acceptance thresholds.

## Build the comparison

Start in the root of the candidate checkout. Use a fresh PowerShell session, the [Windows build prerequisites](WINDOWS-DEV.md), 64-bit Python 3.10 or newer and `psutil` for the startup timer. Use the same Rust toolchain, Clang, DLLs and power mode for both builds. If using checkout-local Clang, set `LIBCLANG_PATH` and the header path as described in the setup guide so the baseline can find them too.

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
@'
import hashlib, pathlib, sys
rows = [
    f"{i},Station {i%71},section-{i%27},{1234567*i%100000},mV,\u0394{i%21},{'Y' if i%5 else ''},{'log'*(i%7)}"
    for i in range(4097)
]
data = "\n".join(rows).encode()
assert hashlib.sha256(data).hexdigest() == "689017d1be6d1b7a8bedcf87b3b8050706fa76c15c468b7e2ad4ba9911a8c75b"
pathlib.Path(sys.argv[1]).write_bytes(data)
'@ | python - $sheet
if ($LASTEXITCODE) { throw 'CSV verification failed' }
```

## Measure launches and idle memory

The startup script uses commas to separate environment settings, so use paths without commas. Keep the desktop clear for visible launches. Close only development viewers you started. The idle script uses hidden windows and separate profiles. Save the output, including any slow or incomplete launches. Run the startup script a second time with the builds in the opposite order, because it always launches them in the order given.

```powershell
$env:ICED_BACKEND = $null
$env:WGPU_BACKEND = $null
$env:APOCHROMATIC_HIDDEN = $null
$env:APOCHROMATIC_STARTUP = $null
$pdf = Join-Path $root 'crates\apochromatic\assets\Markup playground.pdf'
$png = Join-Path $root 'docs\screenshots\book-dark.png'
python scripts/startup-time.py --runs 8 $before $after
python scripts/idle-memory.py --runs 6 --idle 8 $before $after
foreach ($file in $sheet, $pdf, $png) {
    python scripts/startup-time.py --runs 8 --file $file $before $after
    python scripts/idle-memory.py --runs 6 --idle 8 --file $file $before $after
}
python scripts/idle-memory.py --idle 12 --steps $sheet $pdf $png -- $before $after
```

Record first picture, CPU milliseconds to first picture, private working set, total and peak working sets, commit and memory after closing each document. Report private working set separately from total working set. The launch CPU interval ends at first picture on Windows. The earlier Linux launch benchmark used a full second.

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
