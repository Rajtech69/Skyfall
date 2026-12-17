# Build the Skyfall setup EXE (NSIS).
#
# Produces: release\Skyfall-Setup-0.1.0.exe  (per-user install, no admin)
#
# Prereqs:
#   - release\Skyfall-Portable must contain skyfall-app.exe, skyfall-brain.exe
#     and WebView2Loader.dll (see installer\package.ps1 step 2, or copy a
#     release build there yourself).
#   - NSIS: if makensis is not on PATH, this script downloads the portable
#     NSIS zip used by the Tauri bundler into %TEMP%\opencode.
#
# Usage:  pwsh installer/build-setup.ps1
param([string]$NsisDir)
$ErrorActionPreference = "Stop"

$here = $PSScriptRoot
$root = Split-Path -Parent $here
$portable = Join-Path $root "release/Skyfall-Portable"
foreach ($file in "skyfall-app.exe", "skyfall-brain.exe", "WebView2Loader.dll") {
    if (-not (Test-Path -LiteralPath (Join-Path $portable $file))) {
        throw "missing $portable\$file - build the app and portable bundle first"
    }
}

$makensis = $null
if ($NsisDir) { $makensis = Join-Path $NsisDir "makensis.exe" }
if (-not $makensis -or -not (Test-Path $makensis)) {
    $onPath = Get-Command makensis -ErrorAction SilentlyContinue
    if ($onPath) { $makensis = $onPath.Source }
}
if (-not $makensis -or -not (Test-Path $makensis)) {
    $tools = Join-Path $env:TEMP "opencode/nsis-3.13"
    $zip = Join-Path $env:TEMP "opencode/nsis-3.13.zip"
    if (-not (Test-Path (Join-Path $tools "makensis.exe"))) {
        New-Item -ItemType Directory -Force -Path (Split-Path $zip) | Out-Null
        Write-Host "Downloading NSIS 3.13..."
        Invoke-WebRequest -Uri "https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip" -OutFile $zip
        Expand-Archive -Path $zip -DestinationPath $tools -Force
    }
    $makensis = (Get-ChildItem $tools -Recurse -Include makensis.exe | Select-Object -First 1).FullName
}
if (-not $makensis) { throw "could not locate makensis.exe" }

Push-Location $here
try {
    & $makensis "/V2" "skyfall.nsi"
    if ($LASTEXITCODE -ne 0) { throw "makensis failed with exit code $LASTEXITCODE" }
}
finally { Pop-Location }

$setup = Join-Path $root "release/Skyfall-Setup-0.1.0.exe"
if (-not (Test-Path -LiteralPath $setup)) { throw "installer was not produced" }
Get-Item $setup | Select-Object FullName, Length, LastWriteTime
