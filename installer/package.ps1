# Build release artifacts for Skyfall
# Produces: MSI + NSIS installer (via the Tauri bundler) and a portable zip.
#
# Prereqs (once per machine):
#   cargo install tauri-cli --version "^2"
#   rustup default stable-x86_64-pc-windows-msvc   # MSVC toolchain + VS Build Tools
#
# Usage:  pwsh installer/package.ps1
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    # 1. Build the no-Python-required brain executable and bundle both parts.
    & (Join-Path $PSScriptRoot "build-brain.ps1")
    if ($LASTEXITCODE -ne 0) { throw "Could not build the Skyfall brain sidecar." }
    cargo tauri build --manifest-path client/Cargo.toml -p skyfall-app --config client/crates/app-tauri/tauri.bundle.conf.json
    if ($LASTEXITCODE -ne 0) { throw "Tauri could not build the installers." }

    # 2. Portable zip: shell + brain sidecar + docs
    $portable = Join-Path $root "release/Skyfall-Portable"
    New-Item -ItemType Directory -Force -Path $portable | Out-Null

    $exe = Join-Path $root "client/target/release/skyfall-app.exe"
    if (-not (Test-Path $exe)) { throw "missing $exe" }
    Copy-Item $exe $portable
    Copy-Item (Join-Path $root "client/crates/app-tauri/binaries/skyfall-brain-*.exe") $portable

    Copy-Item (Join-Path $root "README.md") $portable
    Copy-Item (Join-Path $root "LICENSE") $portable
    New-Item -ItemType Directory -Force -Path (Join-Path $portable "docs") | Out-Null
    Copy-Item (Join-Path $root "docs/*.md") (Join-Path $portable "docs")

    $zip = Join-Path $root "release/Skyfall-Portable.zip"
    if (Test-Path $zip) { Remove-Item $zip }
    Compress-Archive -Path "$portable/*" -DestinationPath $zip

    Write-Host ""
    Write-Host "Artifacts:"
    Get-ChildItem (Join-Path $root "release") | Select-Object Name, Length
    Get-ChildItem (Join-Path $root "client/target/release/bundle") -Recurse -Include *.msi, *.exe |
        Select-Object FullName
}
finally {
    Pop-Location
}
