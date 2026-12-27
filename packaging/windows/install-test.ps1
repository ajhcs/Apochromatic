# Installs Apochromatic from the MSI, checks that it starts, uninstalls
# it and starts the portable zip. Run in an x64 Windows container without
# the Visual C++ Redistributable and on a Windows ARM64 runner by
# .github/workflows/install-test.yml:
#
#   install-test.ps1 -Packages C:\packages [-SystemDlls C:\packages\system-dlls.txt]
#
# SystemDlls lists the Windows DLLs Apochromatic loads (check-dlls.py
# --system-list), to name the one missing should Apochromatic not start.
param(
    [Parameter(Mandatory)] [string] $Packages,
    [string] $SystemDlls,
    [ValidateSet('x64', 'arm64')] [string] $Arch = 'x64'
)
$ErrorActionPreference = 'Stop'

function Test-Starts([string] $exe) {
    $out = Join-Path $env:TEMP 'version.txt'
    $run = Start-Process $exe -ArgumentList '--version' -Wait -PassThru -NoNewWindow -RedirectStandardOutput $out
    $version = (Get-Content -Raw $out -ErrorAction SilentlyContinue)
    if ($run.ExitCode -ne 0 -or $version -notmatch '^Apochromatic \d') {
        $code = '0x{0:X8}' -f $run.ExitCode
        $why = if ($code -eq '0xC0000135') { ': a DLL it loads is missing' } else { '' }
        $dir = Split-Path $exe
        foreach ($dll in @(Get-ChildItem $dir -Filter *.dll | ForEach-Object Name)) { Write-Host "  beside it: $dll" }
        if ($SystemDlls) {
            foreach ($dll in Get-Content $SystemDlls) {
                if (-not (Test-Path (Join-Path $env:windir "System32\$dll"))) { Write-Host "  not in this Windows: $dll" }
            }
        }
        throw "$exe --version exited with $code$why"
    }
    Write-Host "$exe starts: $($version.Trim())"
}

# The x64 container checks that the bundled runtime is sufficient.
if ($Arch -eq 'x64') {
    foreach ($dll in 'msvcp140.dll', 'vcruntime140.dll') {
        if (Test-Path (Join-Path $env:windir "System32\$dll")) {
            throw "$dll is already in System32: this Windows is not clean"
        }
    }
    Write-Host "Windows $([Environment]::OSVersion.Version), without the Visual C++ runtime"
}

$msi = Get-ChildItem $Packages -Filter "Apochromatic-*-$Arch.msi" | Select-Object -First 1
if (-not $msi) { throw "No $Arch MSI in $Packages" }
$log = Join-Path $env:TEMP 'install.log'
$install = Start-Process msiexec.exe -ArgumentList '/i', "`"$($msi.FullName)`"", '/qn', '/norestart', '/l*v', "`"$log`"" -Wait -PassThru
if ($install.ExitCode -ne 0) {
    Get-Content $log -Tail 40
    throw "Installing $($msi.Name) exited with $($install.ExitCode)"
}
$exe = Join-Path $env:LOCALAPPDATA 'Programs\Apochromatic\Apochromatic.exe'
if (-not (Test-Path $exe)) { throw "The MSI did not install $exe" }
Test-Starts $exe

# The user's default is never changed. Check what Explorer will read if
# they pick Apochromatic, including extension aliases and the fallback.
$installed = Split-Path -Parent $exe
$associations = Get-Item -LiteralPath 'HKCU:\Software\ajhcs\Apochromatic\Capabilities\FileAssociations'
$expected = @{
    pdf='PDF'; png='PNG'; jpg='JPG'; jpeg='JPG'; jfif='JPG'; jpe='JPG'
    gif='GIF'; webp='WEBP'; heic='HEIC'; heif='HEIC'; bmp='BMP'
    tif='TIFF'; tiff='TIFF'; svg='SVG'; svgz='SVG'; md='Document'
    docx='Document'; docm='Document'; dotx='Document'; dotm='Document'
    pptx='Document'; potx='Document'; csv='Document'; xlsx='Document'
    epub='Document'; html='Document'
}
foreach ($extension in $expected.Keys) {
    $type = $expected[$extension]
    $class = $associations.GetValue(".$extension")
    if ($class -ne "Apochromatic.$type") { throw "Unexpected ProgID for .$extension" }
    $icon = if ($type -eq 'Document') { $exe } else { Join-Path $installed "ICO\Apochromatic-$type.ico" }
    $actual = (Get-Item -LiteralPath "HKCU:\Software\Classes\$class\DefaultIcon").GetValue('')
    if ($actual -ne "`"$icon`",0" -or !(Test-Path -LiteralPath $icon)) {
        throw "Missing or incorrect icon for $class"
    }
}

$uninstall = Start-Process msiexec.exe -ArgumentList '/x', "`"$($msi.FullName)`"", '/qn', '/norestart' -Wait -PassThru
if ($uninstall.ExitCode -ne 0) { throw "Uninstalling exited with $($uninstall.ExitCode)" }
if (Test-Path (Split-Path $exe)) { throw "Uninstalling left $(Split-Path $exe) behind" }
Write-Host "$($msi.Name) installs, starts and uninstalls"

$zip = Get-ChildItem $Packages -Filter "Apochromatic-*-$Arch-windows.zip" | Select-Object -First 1
if (-not $zip) { throw "No $Arch zip in $Packages" }
$portable = Join-Path $env:TEMP 'Apochromatic-portable'
Expand-Archive $zip.FullName -DestinationPath $portable -Force
Test-Starts (Join-Path $portable 'Apochromatic.exe')
Write-Host "$($zip.Name) starts"
