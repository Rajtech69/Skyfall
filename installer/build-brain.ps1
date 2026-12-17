# Build the self-contained Python brain sidecar required by the Tauri bundles.
param([string]$Python)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $Python) {
    $venvPython = Join-Path $root "brain/.venv/Scripts/python.exe"
    if (Test-Path -LiteralPath $venvPython) { $Python = $venvPython }
    else { $Python = (Get-Command python -ErrorAction Stop).Source }
}

$output = Join-Path $root "release/brain-dist"
$work = Join-Path $root "release/pyinstaller-work"
$schema = Join-Path $root "protocol/skyfall-protocol.v1.json"
$entry = Join-Path $root "brain/skyfall_brain.py"
$appDir = Join-Path $root "client/crates/app-tauri"
$sidecarDir = Join-Path $appDir "binaries"
New-Item -ItemType Directory -Force -Path $sidecarDir | Out-Null

Push-Location $root
try {
    & $Python -m pip install "-e" "brain/" -r "installer/requirements-build.txt"
    if ($LASTEXITCODE -ne 0) { throw "Could not install the pinned brain packaging dependencies." }

    & $Python -m PyInstaller --noconfirm --clean --onefile --console `
        --name skyfall-brain `
        --paths (Join-Path $root "brain/src") `
        --add-data "$schema;skyfall" `
        --collect-all keyring --collect-all jsonschema --collect-all websockets `
        --collect-all httpx --copy-metadata keyring `
        --distpath $output --workpath $work --specpath $work $entry
    if ($LASTEXITCODE -ne 0) { throw "PyInstaller could not build the Skyfall brain." }

    $hostLine = & rustc -vV | Select-String '^host:'
    if (-not $hostLine) { throw "Could not determine the Rust target triple for the sidecar." }
    $target = $hostLine.ToString().Split(':', 2)[1].Trim()
    $sidecar = Join-Path $sidecarDir "skyfall-brain-$target.exe"
    Copy-Item -LiteralPath (Join-Path $output "skyfall-brain.exe") -Destination $sidecar -Force
    Write-Host "Built bundled brain: $sidecar"
}
finally { Pop-Location }
