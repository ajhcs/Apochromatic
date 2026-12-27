# Build from any working directory. Keep developer settings separate from installed copies.
param(
    [ValidateSet('Run', 'Build', 'Test', 'Check')]
    [string] $Action = 'Run',
    [switch] $Release,
    # Built again in under a minute, but slower than a release; see docs/WINDOWS-DEV.md.
    [switch] $Quick
)

$ErrorActionPreference = 'Stop'
$previous = @{}
foreach ($key in 'LIBCLANG_PATH', 'BINDGEN_EXTRA_CLANG_ARGS', 'APOCHROMATIC_PRODUCTION',
                 'CARGO_PROFILE_DEV_DEBUG', 'CARGO_BUILD_JOBS') {
    $previous[$key] = [Environment]::GetEnvironmentVariable($key)
}

Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    $env:APOCHROMATIC_PRODUCTION = $null
    if (!$env:CARGO_PROFILE_DEV_DEBUG) { $env:CARGO_PROFILE_DEV_DEBUG = '0' }
    if (!$env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = [Math]::Min(10, [Environment]::ProcessorCount) }

    if (!$env:LIBCLANG_PATH) {
        $env:LIBCLANG_PATH = Join-Path $env:ProgramFiles 'LLVM\bin'
        if (Test-Path -LiteralPath '.local\llvm\bin\libclang.dll') {
            $env:LIBCLANG_PATH = (Resolve-Path -LiteralPath '.local\llvm\bin').Path
        }
    }
    if (!(Test-Path -LiteralPath (Join-Path $env:LIBCLANG_PATH 'libclang.dll'))) {
        throw 'Set LIBCLANG_PATH to the directory containing libclang.dll. See docs/WINDOWS-DEV.md.'
    }
    if (!$env:BINDGEN_EXTRA_CLANG_ARGS) {
        $clang = Join-Path $env:LIBCLANG_PATH 'clang.exe'
        if (Test-Path -LiteralPath $clang) {
            $include = Join-Path (& $clang -print-resource-dir) 'include'
        } elseif (Test-Path -LiteralPath '.local\clang-include.txt') {
            $include = (Get-Content -LiteralPath '.local\clang-include.txt' -Raw).Trim()
        } else {
            throw 'Clang headers missing. See docs/WINDOWS-DEV.md.'
        }
        if (!(Test-Path -LiteralPath (Join-Path $include 'stddef.h'))) { throw "Missing stddef.h in $include" }
        $env:BINDGEN_EXTRA_CLANG_ARGS = '-isystem "' + $include + '"'
    }

    $flags = @('--locked')
    if ($Release -and $Quick) { throw 'Either -Release or -Quick.' }
    if ($Release) { $flags += '--release' }
    if ($Quick) { $flags += '--profile', 'quick' }
    if ($Action -in 'Test', 'Check') {
        & cargo $Action.ToLowerInvariant() --workspace @flags
    } else {
        # Cargo reports the executable's real location even with a custom target directory.
        $exe = & cargo build -p apochromatic --bin Apochromatic @flags --message-format=json-render-diagnostics |
            ForEach-Object { ConvertFrom-Json -InputObject $_ } |
            Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'Apochromatic' } |
            Select-Object -ExpandProperty executable
    }
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed with exit code $LASTEXITCODE" }
    if ($Action -in 'Test', 'Check') { return }
    if (!$exe) { throw 'Cargo did not report an Apochromatic executable.' }

    $output = Split-Path -Parent $exe
    foreach ($name in 'heif.dll', 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
        $source = Join-Path '.local\runtime' $name
        if (Test-Path -LiteralPath $source) { Copy-Item -LiteralPath $source -Destination $output }
    }
    Write-Host $exe
    if ($Action -eq 'Run') { & $exe }
} finally {
    Pop-Location
    foreach ($key in $previous.Keys) { [Environment]::SetEnvironmentVariable($key, $previous[$key]) }
}
