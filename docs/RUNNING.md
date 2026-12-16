# Running Skyfall on your PC

First-run guide. The brain works today; the Windows shell needs one build on
your machine.

## Prerequisites

| Tool | Why | Check |
|---|---|---|
| Windows 10/11 | target OS | — |
| Visual Studio Build Tools (C++ workload) | MSVC linker for Rust | `where link` finds it after install |
| Rust stable (MSVC) | `rustup default stable-x86_64-pc-windows-msvc` | `cargo --version` |
| Python 3.12 | brain runtime | `python --version` |
| WebView2 runtime | Tauri webview (preinstalled on Win11) | — |
| whisper.cpp + `ggml-small.en.bin` | optional: offline voice input | see below |

## 1. Install the brain

```
cd brain
python -m venv .venv
.venv\Scripts\pip install -e .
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

- Type a task in the window (voice input later) and press Send.
- Tray icon: switch Guide/Act, mute spoken replies, quit.
- `Ctrl+Alt+Space` = push-to-talk. `Esc` twice = emergency stop.

## Optional: offline voice

1. Download whisper.cpp release (`whisper-cli.exe`) and a model
   (`ggml-small.en.bin`) from its GitHub releases.
2. Put them somewhere stable and point Skyfall at them (Settings UI lands in a
   later build; for now `WhisperCliTranscriber::new(exe, model)` in
   `app-tauri`'s voice path).

## Troubleshooting

| Symptom | Fix |
|---|---|
| `error: linker link.exe not found` | install VS Build Tools with the C++ workload, reopen the shell |
| `icu_... build script` failure | sandbox-only issue (this repo's dev box); a normal PC is unaffected |
| Brain not starting from the app | set `SKYFALL_BRAIN_CMD` to the full command that works in a terminal |
| `no Gemini API key` error in the app | run step 2, or set `GEMINI_API_KEY` for the session |
| Overlay invisible | it is click-through by design; it appears when an action arrives |
| Mic not found | Windows Settings → Privacy → Microphone, allow desktop apps |

When something fails, paste the console output (or `cargo check` errors) back
into the chat and it gets fixed.
