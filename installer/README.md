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

## Standalone setup EXE (no Tauri CLI needed)

When only the Rust app has been built (no `cargo tauri` available),
`installer/build-setup.ps1` compiles `installer/skyfall.nsi` with NSIS into
`release\Skyfall-Setup-0.1.0.exe`:

```
pwsh installer/build-setup.ps1
```

It installs per-user into `%LOCALAPPDATA%\Programs\Skyfall` (no admin prompt),
creates Start Menu and Desktop shortcuts, registers an uninstaller in
Apps & features, ships the brain sidecar and `WebView2Loader.dll`, and checks
for the WebView2 runtime before installing. Inputs come from
`release\Skyfall-Portable`; NSIS is downloaded to `%TEMP%` automatically when
`makensis` is not on `PATH`.
