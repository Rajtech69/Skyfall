# Skyfall one-file installer
#
# Does everything in one run:
#   1. finds the Windows installer (MSI): a local one next to this script,
#      or the latest CI build downloaded from GitHub,
#   2. installs the app,
#   3. sets up the brain (Python package),
#   4. stores your API key in Windows Credential Manager.
#
# Usage:  right-click install.bat -> Run, or:
#         powershell -ExecutionPolicy Bypass -File install.ps1
#
# If no MSI exists yet, first get one from GitHub Actions
# (repo -> Actions -> CI -> Run workflow -> download
#  "skyfall-windows-installers" artifact) and drop the .msi next to this file.

$ErrorActionPreference = "Stop"
$repo = "Rajtech69/Skyfall"
$root = $PSScriptRoot

function Write-Step($text) { Write-Host "`n== $text" -ForegroundColor Cyan }

# ---------- 1. locate the MSI ----------

Write-Step "Looking for the Windows installer (MSI)"
$msi = Get-ChildItem "$root\*.msi", "$root\release\*.msi", "$root\installer\*.msi" -ErrorAction SilentlyContinue |
    Select-Object -First 1

if (-not $msi) {
    Write-Host "No local MSI. Trying to download the latest CI build..."
    $gh = Get-Command gh -ErrorAction SilentlyContinue
    if (-not $gh) {
        throw @"
No MSI found and GitHub CLI (gh) is not installed.
Either:
  - download the MSI artifact from GitHub Actions and put it next to this script, or
  - install gh (winget install GitHub.cli) and run this again.
"@
    }
    $run = gh run list --repo $repo --workflow CI --limit 20 --json databaseId,status,conclusion |
        ConvertFrom-Json |
        Where-Object { $_.status -eq "completed" -and $_.conclusion -eq "success" } |
        Select-Object -First 1
    if (-not $run) { throw "No successful CI run found on $repo. Run the CI workflow first (Actions -> CI -> Run workflow)." }
    Write-Host "Downloading artifacts from run $($run.databaseId)..."
    New-Item -ItemType Directory -Force -Path "$root\release" | Out-Null
    gh run download $run.databaseId --repo $repo --name skyfall-windows-installers --dir "$root\release"
    $msi = Get-ChildItem "$root\release\*.msi" | Select-Object -First 1
    if (-not $msi) { throw "The CI artifact contained no MSI." }
}

Write-Host "Installer: $($msi.FullName)"

# ---------- 2. install the app ----------

Write-Step "Installing Skyfall"
$p = Start-Process msiexec.exe -ArgumentList "/i `"$($msi.FullName)`" /passive /norestart" -Wait -PassThru
if ($p.ExitCode -ne 0 -and $p.ExitCode -ne 3010) {
    throw "MSI installation failed with exit code $($p.ExitCode)."
}
Write-Host "Skyfall installed."

# ---------- 3. set up the brain ----------

Write-Step "Setting up the brain"
$brain = Join-Path $root "brain"
$py = "$brain\.venv\Scripts\python.exe"
if (Test-Path $py) {
    Write-Host "Using existing venv: $py"
} else {
    $python = Get-Command python -ErrorAction SilentlyContinue
    if (-not $python) {
        $uv = Get-Command uv -ErrorAction SilentlyContinue
        if ($uv) {
            & uv venv "$brain\.venv" --python 3.12
        } else {
            throw "No Python found. Install Python 3.12 (or uv) and run this again."
        }
    } else {
        & $python.Source -m venv "$brain\.venv"
    }
}
& $py -m pip install --quiet -e $brain
Write-Host "Brain installed."

# ---------- 4. API key ----------

Write-Step "API key (stored in Windows Credential Manager)"
& $py -m skyfall.keys list
Write-Host "Press Enter at the prompt to skip, or paste a key to store it now:"
& $py -m skyfall.keys set gemini

# ---------- done ----------

Write-Host ""
Write-Host "Done. Launch Skyfall from the Start menu." -ForegroundColor Green
Write-Host "  - Settings panel: provider/model/mode/mute"
Write-Host "  - Ctrl+Alt+Space: push-to-talk, Esc twice: emergency stop"
