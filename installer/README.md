# Installer

Release artifacts are produced by `installer/package.ps1`:

| Artifact | How |
|---|---|
| `Skyfall_0.1.0_x64_en-US.msi` | Tauri bundler (WiX), includes the brain runtime |
| `Skyfall_0.1.0_x64-setup.exe` | Tauri bundler (NSIS), includes the brain runtime |
| `Skyfall-Portable.zip` | shell exe + brain sidecar + docs, zipped by the script |

The installers and portable build include a self-contained brain executable;
users do not need to install Python or set `SKYFALL_BRAIN_CMD`.

The shell is a per-monitor DPI aware Windows app; the MSI installs to
`%LOCALAPPDATA%\Skyfall` by default (per-user, no admin prompt).
