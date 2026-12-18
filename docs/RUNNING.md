# Running Skyfall on your PC

First-run guide. The brain works today; the Windows shell needs one build on
your machine.

## Prerequisites

| Tool | Why | Check |
|---|---|---|
| Windows 10/11 | target OS | — |
| Visual Studio Build Tools (C++ workload) | MSVC linker for Rust | `where link` finds it after install |
| Rust stable (MSVC) | `rustup default stable-x86_64-pc-windows-msvc` | `cargo --version` |
| Python 3.12 | building the brain bundle | `python --version` |
| WebView2 runtime | Tauri webview (preinstalled on Win11) | — |
| whisper.cpp + `ggml-small.en.bin` | optional override only: voice input is built in | see below |

## 1. Install the brain

The release MSI/EXE bundles the brain and does not need a separate Python
installation. For a source checkout or development run:

```
cd brain
python -m venv .venv
.venv\Scripts\python.exe -m pip install -e .
```

## 2. Store your API key (never in a file)

```
.venv\Scripts\python -m skyfall.keys set gemini
```

(prompts with hidden input; stored in Windows Credential Manager, service
`skyfall`). Check with `python -m skyfall.keys list`.

## 3. Build and run the shell

```
cd client
cargo test            # runs the Rust test suite
cargo run -p skyfall-app
```

The shell spawns the brain (default command `skyfall-brain`, or set
`SKYFALL_BRAIN_CMD` to override, e.g.
`SKYFALL_BRAIN_CMD=D:\...\brain\.venv\Scripts\python.exe -m skyfall.planner`).

## 4. Use it

- Type a task in the window and press Send, or hold `Ctrl+Alt+Space` and speak
  (voice works out of the box with the built-in model; see below).
- The **Settings** panel in the window: choose a provider, paste and save its
  key, load the models available to that key, and select a model. Keys stay in
  Windows Credential Manager.
- Tray icon: switch Guide/Act, mute spoken replies, quit.
- `F8` or `Ctrl+Alt+Space` = tap to listen (tap again or pause to transcribe). `Esc` twice = emergency stop.

## Voice input & output (zero setup)

Nothing to install or configure. `skyfall-app.exe` embeds an offline voice
pipeline:

1. **Capture**: WASAPI microphone capture (shared mode, any mix format
   downmixed to 16 kHz mono s16le).
2. **Denoise**: pure-Rust RNNoise (`nnnoiseless`), in-process, no DLLs.
3. **Voice gate**: pure-Rust RNN VAD (`earshot`) rejects silence, taps and
   clicks before transcription.
4. **Speech-to-text**: Whisper `tiny.en` (Q8_0 GGUF, ~42 MB) compiled into the
   exe and run by the pure-Rust `candle` runtime on CPU. No Python venv, no
   `whisper-cli.exe`, no model files on disk, no network.
5. **Speech output**: Windows built-in SAPI voice (already part of Windows).
   Spoken replies are muted by default; enable them from the tray
   ("Mute spoken replies" checkbox) or the Mute spoken replies switch in
   Settings. They respect the mute toggle immediately.

Hold `Ctrl+Alt+Space`, speak, and release. The status line shows
`listening…` → `transcribing speech…` → `heard: …`. Silence or too-short taps
show `no speech detected`. `Esc` twice cancels capture and stops everything.

**Optional override**: if you already use whisper.cpp, you can point
*Whisper executable* and *Whisper model* in **Provider & preferences** at
`whisper-cli.exe` and a ggml model (or set `SKYFALL_WHISPER_EXE` /
`SKYFALL_WHISPER_MODEL`). Both files must exist; otherwise Skyfall simply uses
the built-in model. The first transcription loads the embedded model
(one-time pause of a second or two), then reuses it.

## Troubleshooting

| Symptom | Fix |
|---|---|
| `Program 'pip.exe' failed to run: An Application Control policy has blocked this file` | use `python -m pip` instead of `pip` (the venv python runs, the pip launcher exe is blocked) |
| `Python was not found` | no system Python on PATH; use the full path `.venv\Scripts\python.exe` |
| `icu_... build script ... blocked by Application Control policy` | this machine's App Control policy blocks some freshly built executables. Build the app on GitHub Actions (the `package` CI job uploads the MSI) or another PC, then install the MSI here |
| `error: linker link.exe not found` | install VS Build Tools with the C++ workload, reopen the shell |
| Brain not starting from the app | reinstall a release that bundles the brain; for a source build, set `SKYFALL_BRAIN_CMD` to a command that works in a terminal |
| `no Gemini API key` error in the app | run step 2, or set `GEMINI_API_KEY` for the session |
| Overlay invisible | it is click-through by design; it appears when an action arrives |
| Mic not found | Windows Settings → Privacy → Microphone, allow desktop apps |

When something fails, paste the console output (or `cargo check` errors) back
into the chat and it gets fixed.
