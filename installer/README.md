# Installer

Release artifacts are produced by `installer/package.ps1`:

| Artifact | How |
|---|---|
| `Skyfall_0.1.0_x64_en-US.msi` | Tauri bundler (WiX), configured in `tauri.conf.json` |
| `Skyfall_0.1.0_x64-setup.exe` | Tauri bundler (NSIS) |
| `Skyfall-Portable.zip` | shell exe + brain wheel + docs, zipped by the script |

The portable build needs the brain wheel installed once
(`pip install skyfall-*.whl`) so the shell can launch `skyfall-brain`.

The shell is a per-monitor DPI aware Windows app; the MSI installs to
`%LOCALAPPDATA%\Skyfall` by default (per-user, no admin prompt).
