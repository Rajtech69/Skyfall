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
    # 1. Windows shell + brain (MSI + NSIS installers, from tauri.conf.json)
    cargo tauri build --manifest-path client/Cargo.toml -p skyfall-app

    # 2. Portable zip: shell exe + brain wheel + docs
    $portable = Join-Path $root "release/Skyfall-Portable"
    New-Item -ItemType Directory -Force -Path $portable | Out-Null

    $exe = Join-Path $root "client/target/release/skyfall-app.exe"
    if (-not (Test-Path $exe)) { throw "missing $exe" }
    Copy-Item $exe $portable

    Copy-Item (Join-Path $root "README.md") $portable
    Copy-Item (Join-Path $root "LICENSE") $portable
    New-Item -ItemType Directory -Force -Path (Join-Path $portable "docs") | Out-Null
    Copy-Item (Join-Path $root "docs/*.md") (Join-Path $portable "docs")

    # Brain wheel (the shell launches `skyfall-brain`, installed from this wheel)
    Push-Location (Join-Path $root "brain")
    try { & "python" -m build --wheel --outdir $portable } finally { Pop-Location }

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
