# Builds standalone rustwisp.exe on Windows 10/11 (with embedded Logo 03 .ico)
# and optionally compiles rustwisp-setup.exe if Inno Setup (ISCC.exe) is installed.
$ErrorActionPreference = "Stop"

function Get-OpusGenerator {
    # opusic-sys 0.7.9 selects Ninja before consulting the cmake crate.
    if (Get-Command ninja.exe -CommandType Application -ErrorAction SilentlyContinue) {
        ninja.exe --version | Out-Null
        if ($LASTEXITCODE -eq 0) { return "Ninja" }
    }

    # cmake-rs otherwise assumes any make.exe implies a working MSYS shell.
    if (Get-Command mingw32-make.exe -CommandType Application -ErrorAction SilentlyContinue) {
        return "MinGW Makefiles"
    }
    if ((Get-Command make.exe -CommandType Application -ErrorAction SilentlyContinue) -and
        (Get-Command sh.exe -CommandType Application -ErrorAction SilentlyContinue)) {
        return "MSYS Makefiles"
    }
    throw "Windows GNU needs Ninja, mingw32-make.exe, or MSYS make.exe with sh.exe. Run 'winget install --id Ninja-build.Ninja -e', reopen PowerShell, then re-run .\build-windows.ps1."
}

Push-Location -LiteralPath $PSScriptRoot
$generatorKey = "CMAKE_GENERATOR_x86_64-pc-windows-gnu"
$previousGenerator = [Environment]::GetEnvironmentVariable($generatorKey)
try {
    foreach ($tool in @("cargo", "rustc", "cmake")) {
        if (-not (Get-Command $tool -CommandType Application -ErrorAction SilentlyContinue)) {
            throw "Missing $tool on PATH. See README.md."
        }
    }
    cmake --version
    if ($LASTEXITCODE -ne 0) { throw "CMake is installed but cannot start." }
    $target = $env:CARGO_BUILD_TARGET
    if (-not $target) {
        $target = (rustc -vV | Where-Object { $_ -like "host: *" }) -replace '^host: ', ''
        if ($LASTEXITCODE -ne 0) { throw "Cannot determine the Rust toolchain. Check rustc -vV." }
    }
    if ($target -notin @("x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc")) {
        throw "Unsupported target '$target'. Select the native x64 Windows GNU or MSVC toolchain."
    }
    $metadata = cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw "Cannot resolve Cargo target directory." }
    $project = $metadata | ConvertFrom-Json
    $version = ($project.packages | Where-Object { $_.name -eq "rustwisp" }).version
    if (-not $version) { throw "RustWisp package version is missing." }
    $targetDir = Join-Path $project.target_directory $target
    $cleanArgs = @("clean", "--release", "-p", "opusic-sys", "--target", $target)
    $exePath = Join-Path $targetDir "release\rustwisp.exe"
    $dist = Join-Path $PSScriptRoot "dist"
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $portable = Join-Path $dist "rustwisp.exe"
    $setup = Join-Path $dist "rustwisp-setup.exe"
    foreach ($old in @($portable, $setup)) {
        if (Test-Path -LiteralPath $old -PathType Leaf) { Remove-Item -LiteralPath $old -Force }
    }
    Write-Host "Target: $target"
    if ($target -eq "x86_64-pc-windows-gnu") {
        $generator = Get-OpusGenerator
        [Environment]::SetEnvironmentVariable($generatorKey, $generator)
        Write-Host "CMake generator for ${target}: $generator"

        # CMake cannot reuse a build tree configured with a different generator.
        $cachePaths = @(
            (Join-Path $targetDir "release\build\opusic-sys-*\out\build\CMakeCache.txt")
            (Join-Path $targetDir "release\build\opusic-sys\*\out\build\CMakeCache.txt")
        )
        foreach ($cache in Get-ChildItem -Path $cachePaths -File -ErrorAction SilentlyContinue) {
            $entry = Select-String -LiteralPath $cache.FullName -Pattern '^CMAKE_GENERATOR:INTERNAL=(.+)$'
            if ($entry -and $entry.Matches[0].Groups[1].Value -ne $generator) {
                Write-Host "Generator changed. Cleaning only the release build of opusic-sys."
                & cargo @cleanArgs
                if ($LASTEXITCODE -ne 0) { throw "Failed to clear the previous opusic-sys build." }
                break
            }
        }
    }

    Write-Host "Building RustWisp v$version for $target..." -ForegroundColor Cyan
    cargo build --locked --release --bin rustwisp --target $target --features "voip-camera,voip-opus"
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release --features voip-camera,voip-opus failed with exit code $LASTEXITCODE"
    }
} finally {
    [Environment]::SetEnvironmentVariable($generatorKey, $previousGenerator)
    Pop-Location
}

if (-not (Test-Path $exePath)) {
    throw "Expected binary not found at $exePath"
}
$actual = (Get-Item -LiteralPath $exePath).VersionInfo.ProductVersion
if ($actual -ne $version -and $actual -ne "$version.0") {
    throw "Unexpected product version '$actual' at $exePath. Expected $version."
}
Copy-Item -LiteralPath $exePath -Destination $portable -Force
if ((Get-FileHash $portable).Hash -ne (Get-FileHash $exePath).Hash) {
    throw "Portable executable does not match the Cargo output."
}
Write-Host "Standalone RustWisp v$version ready: $portable" -ForegroundColor Green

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
    & $iscc "/DMyAppVersion=$version" "/DAppBinary=$portable" (Join-Path $PSScriptRoot "installer\setup.iss")
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed. The portable EXE is at $exePath." }
    if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) { throw "Missing installer at $setup" }
    Write-Host "Installer ready: dist\rustwisp-setup.exe" -ForegroundColor Green
} else {
    Write-Host "Inno Setup (ISCC.exe) not found. Portable .exe is ready at $exePath." -ForegroundColor Yellow
    Write-Host "To build setup.exe, install Inno Setup 7 (or 6) and re-run .\build-windows.ps1" -ForegroundColor Yellow
}
