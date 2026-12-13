# Builds standalone rustwisp.exe on Windows 10/11 (with embedded Logo 03 .ico)
# and optionally compiles rustwisp-setup.exe if Inno Setup (ISCC.exe) is installed.
$ErrorActionPreference = "Stop"

Write-Host "Building RustWisp (rustwisp.exe - release, native wgpu + HD webcam, zero WebView)..." -ForegroundColor Cyan
cargo build --release --features voip-camera
if ($LASTEXITCODE -ne 0) {
    throw "cargo build --release --features voip-camera failed with exit code $LASTEXITCODE"
}

$exePath = Join-Path $PSScriptRoot "target\release\rustwisp.exe"
if (-not (Test-Path $exePath)) {
    throw "Expected binary not found at $exePath"
}
Write-Host "Standalone .exe ready: $exePath" -ForegroundColor Green

$iscc = $null
$isccCmd = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
if ($isccCmd) {
    $iscc = $isccCmd.Source
} else {
    $candidates = @(
        "C:\Program Files\Inno Setup 7\ISCC.exe",
        "C:\Program Files (x86)\Inno Setup 7\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe",
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 7\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    )
    foreach ($p in $candidates) {
        if (Test-Path $p) {
            $iscc = $p
            break
        }
    }
}

if ($iscc) {
    Write-Host "Compiling Windows installer (rustwisp-setup.exe)..." -ForegroundColor Cyan
    & $iscc (Join-Path $PSScriptRoot "installer\setup.iss")
    Write-Host "Installer ready: rust-native\dist\rustwisp-setup.exe" -ForegroundColor Green
} else {
    Write-Host "Inno Setup (ISCC.exe) not found. Portable .exe is ready at $exePath." -ForegroundColor Yellow
    Write-Host "To build setup.exe, install Inno Setup 7 (or 6) and re-run .\build-windows.ps1" -ForegroundColor Yellow
}
