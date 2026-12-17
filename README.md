# Skyfall

**Skyfall is an open-source, Windows-native voice and screen agent** — the Windows counterpart of [Freefall](https://github.com/walidboulanouar/freefall) (macOS-only).

You speak or type a task. Skyfall captures your screen, asks a vision-capable model for **one action at a time**, shows it on a click-through overlay, executes it through a safety gate, re-captures the screen, and repeats until the task is done or stopped.

- **Voice input works out of the box.** Push-to-talk → WASAPI capture → RNNoise → RNN voice gate → embedded Whisper `tiny.en` on the pure-Rust `candle` runtime. No Python venv, no `whisper-cli.exe`, no model download, no Settings paths.
- **Voice output is built in.** Windows SAPI TTS, muted by default, toggled from the tray or Settings.
- **Everything safety-critical is local.** Screen capture, input injection, the safety gate, voice capture and speech-to-text run on your PC. Planning uses the provider and API key you choose.
- **14 animated cursor states** ship with the overlay. [Open the live gallery](client/crates/app-tauri/ui/cursor-pack/index.html) or jump to [Cursor animations](#cursor-animations).

## Contents

- [What Skyfall does](#what-skyfall-does)
- [Cursor animations](#cursor-animations)
- [Voice input and output](#voice-input-and-output)
- [Quick start](#quick-start)
- [Using Skyfall](#using-skyfall)
- [Providers](#providers)
- [Safety](#safety)
- [Architecture](#architecture)
- [Development and testing](#development-and-testing)
- [Build the installers](#build-the-installers)
- [Repository layout](#repository-layout)
- [License](#license)

## What Skyfall does

| Capability | Details |
|---|---|
| **One action at a time** | The brain asks for a single click, type, scroll, key chord, wait or done decision, then observes the result before the next step. |
| **Screen understanding** | Multi-monitor DXGI Desktop Duplication capture with DPI-correct image coordinates, plus a Windows UI Automation tree for visible controls. |
| **Safety gate** | Password fields and UAC are hard-blocked. Payments, messages, installs, settings, terminal input, deletions and browser navigation require confirmation. |
| **Guide mode** | Skyfall can point, highlight and explain without clicking or typing. |
| **Kill switch** | Press `Esc` twice quickly to stop the task, release the microphone and discard a partial utterance. |
| **Overlay** | A transparent, click-through cursor with listening, thinking, working, paused, done and error states. |
| **Local-first data** | API keys live in Windows Credential Manager. The brain listens on loopback only. |
| **No accounts** | Skyfall does not create an account or send telemetry. |

## Cursor animations

Skyfall's overlay cursor is a set of **14 hand-refined, standalone HTML/CSS animations**: 8 core states and 6 variants. Every state has its own motion language, accent color, status pill and a `prefers-reduced-motion` still pose.

**Live gallery:** open [`client/crates/app-tauri/ui/cursor-pack/index.html`](client/crates/app-tauri/ui/cursor-pack/index.html) in any modern browser to see all 14 animations side by side with filtering, timing metadata, accent badges and links to every standalone file. The gallery is keyboard and screen-reader friendly.

| State / variant | Accent | Loop | Status pill | Motion |
|---|---|---|---|---|
| [**Idle**](client/crates/app-tauri/ui/cursor-pack/cursors/cursor-idle.html) | `#5CC8FF` | 3.6s | None | Weightless float with a breathing aura, clipped specular shimmer and ambient motes. |
| [**Listening**](client/crates/app-tauri/ui/cursor-pack/cursors/cursor-listening.html) | `#5CC8FF` | 2.1s / 1.05s | Listening (live audio bars) | Three harmonic acoustic rings, reactive halo, rhythmic lean-in pulse and glowing tip. |
| [**Thinking**](client/crates/app-tauri/ui/cursor-pack/cursors/cursor-thinking.html) | `#8B7BFF` | 1.8–5.6s | Thinking (3 bouncing dots) | Diagonal liquid-glass sheen sweep with three counter-orbiting neural sparks. |
| [**Working**](client/crates/app-tauri/ui/cursor-pack/cursors/cursor-working.html) | `#5CC8FF` | 3.4s | Working (3 hopping dots) | Closed orbital glide, comet path streak, five motion-blur ghosts and banking tilt. |
| [**Paused**](client/crates/app-tauri/ui/cursor-pack/cursors/cursor-paused.html) | `#FFC857` | 5.4s | Paused (breathing bars) | Warm amber resting sway with single-then-double blink cadence and specular eye glints. |
| [**Done**](client/crates/app-tauri/ui/cursor-pack/cursors/cursor-done.html) | `#4ADE9A` | 3.2s | Done (fading mint pill) | Elastic arrival pop, confirmation ring, six burst sparkles and a spring-drawn checkmark. |
| [**Error**](client/crates/app-tauri/ui/cursor-pack/cursors/cursor-error.html) | `#FF5C8A` | 3.2s | Error (fading coral pill) | Damped horizontal and rotational recoil, warning pulse ring and popping exclamation badge. |
| [**Fall to Target**](client/crates/app-tauri/ui/cursor-pack/cursors/cursor-fall-to-target.html) | `#5CC8FF` | 5.0s | Clicked Search (mint toast) | Gravity-curved dive, dual bloom trail, aerodynamic stretch, impact rebound and radial sparks. |
| [**Fall: Lock-on**](client/crates/app-tauri/ui/cursor-pack/cursors/variants/fall-lockon.html) | `#4ADE9A` | 5.0s | Clicked Send (mint toast) | Targeting brackets snap and laser-scan the button, flash mint on lock, then dive. |
| [**Fall: Meteor**](client/crates/app-tauri/ui/cursor-pack/cursors/variants/fall-meteor.html) | `#5CC8FF` | 5.0s | Clicked target (post-impact toast) | Atmospheric re-entry, starfield, plasma trail, impact flash, camera shake and shockwaves. |
| [**Paused: Curious**](client/crates/app-tauri/ui/cursor-pack/cursors/variants/paused-curious.html) | `#FFC857` | 6.4s | Paused (pulsing dot) | Pupils glance left, right and up with synchronized head tilts and a natural double-blink. |
| [**Paused: Sleepy**](client/crates/app-tauri/ui/cursor-pack/cursors/variants/paused-sleepy.html) | `#FFC857` | 7.4s | Paused (breathing dot) | Drowsy eyelid droop, head nod, floating Zs and a springy startle wake-up. |
| [**Working: Hopscotch**](client/crates/app-tauri/ui/cursor-pack/cursors/variants/working-hopscotch.html) | `#5CC8FF` | 6.0s | Working (hopping dots) | Anticipation crouch, parabolic leaps, landing squash, progress rail and pad ripples. |
| [**Working: Radar**](client/crates/app-tauri/ui/cursor-pack/cursors/variants/working-radar.html) | `#5CC8FF` | 3.0s | Scanning (pulsing dot) | Phosphor radar sweep, crosshairs, sonar pulses, five pinging blips and a tracking cursor. |

The overlay maps app/brain states to cursor states:

| Cursor state | Shown when |
|---|---|
| `idle` | No task, or after stop / kill switch |
| `listening` | Push-to-talk is held and the microphone is capturing |
| `thinking` | A transcript arrived and the model is deciding |
| `working` | An action is executing or the result is being observed |
| `paused` | Waiting for Approve / Deny / Abort |
| `done` | The task finished |
| `error` | Provider error, timeout or failed step |

Full documentation: [docs/CURSOR-ANIMATIONS.md](docs/CURSOR-ANIMATIONS.md). The machine-readable catalog is [`manifest.json`](client/crates/app-tauri/ui/cursor-pack/manifest.json), and each animation is a standalone file under `client/crates/app-tauri/ui/cursor-pack/cursors/`.

## Voice input and output

Voice is **zero setup in the compiled app**:

1. **Capture** — WASAPI shared-mode microphone capture. Any mix format is downmixed to PCM s16le / 16 kHz / mono.
2. **Denoise** — pure-Rust RNNoise via `nnnoiseless`, in process, with no DLLs.
3. **Voice gate** — pure-Rust `earshot` RNN VAD with pre-roll, click rejection and an automatic end-of-utterance hangover.
4. **Speech-to-text** — Whisper `tiny.en` Q8_0 GGUF (~42 MB) compiled into `skyfall-app.exe` and run by the pure-Rust `candle` runtime on CPU. No Python, no external executable, no model download and no network.
5. **Speech output** — Windows SAPI voice (`ISpVoice`). Spoken replies are muted by default; enable them from the tray or the Settings panel.

Hold **`Ctrl+Alt+Space`**, speak, and release. The status moves through `listening…` → `transcribing speech…` → `heard: …`. Silence and very short taps show `no speech detected`. Press **`Esc` twice** to cancel capture and stop everything.

An external `whisper-cli.exe` + ggml model remains available as an **optional override** in Settings or via `SKYFALL_WHISPER_EXE` / `SKYFALL_WHISPER_MODEL`. Both files must exist; otherwise the embedded model is used automatically.

## Quick start

### Use a release build

CI produces the Windows installers and a portable build. Install Skyfall, launch it from the Start menu, add a provider key in Settings, then type or hold `Ctrl+Alt+Space` and speak.

### Run from source

**Requirements**

| Tool | Why |
|---|---|
| Windows 10/11 | Target OS |
| WebView2 runtime | Tauri webview (preinstalled on Windows 11) |
| Rust stable (MSVC) | Client and Tauri shell |
| Visual Studio Build Tools (C++ workload) | MSVC linker for Rust |
| Python 3.12 | Brain development and packaging |

```powershell
# 1. Install the brain (source checkout only; release installers bundle it)
cd brain
python -m venv .venv
.venv\Scripts\python.exe -m pip install -e .

# 2. Store a provider key in Windows Credential Manager
.venv\Scripts\python -m skyfall.keys set gemini

# 3. Build and run the Windows shell
cd ..\client
cargo run -p skyfall-app
```

The shell launches the brain automatically. If `skyfall-brain` is not on `PATH`, point it at the venv:

```powershell
$env:SKYFALL_BRAIN_CMD = "D:\path\to\skyfall\brain\.venv\Scripts\python.exe -m skyfall.planner"
cargo run -p skyfall-app
```

See [docs/RUNNING.md](docs/RUNNING.md) for the full first-run guide and troubleshooting.

## Using Skyfall

1. **Describe the task** — type it in the main window and press Send, or hold `Ctrl+Alt+Space` and speak.
2. **Watch the overlay** — the cursor glides to the target and the next action is highlighted.
3. **Approve risky steps** — payments, messages, installs, settings changes, terminal input, deletions and browser navigation raise an Approve / Deny / Abort prompt.
4. **Stop anytime** — `Esc` twice, the tray **Stop** action, or the stop button in the window.

Useful controls:

| Control | Action |
|---|---|
| `Ctrl+Alt+Space` | Push-to-talk voice input |
| `Esc` twice | Emergency stop / kill switch |
| Tray menu | Act mode, Guide mode, mute spoken replies, quit |
| Settings panel | Provider, model, API key, voice mute, optional Whisper override |

## Providers

Skyfall supports vision-capable providers through a shared adapter layer:

- Gemini
- OpenAI
- Anthropic
- OpenRouter
- Groq
- Ollama (loopback only)
- LM Studio (loopback only)

API keys are stored in **Windows Credential Manager** (service `skyfall`), never in the repository or a settings file. Environment variables are available as a development fallback.

## Safety

Skyfall is designed so that **on-screen text can never change the task or the rules**. Text read from the screen is untrusted data, and context heuristics can only make the safety gate more cautious.

- Password fields and UAC are hard-blocked.
- Risky actions require explicit confirmation.
- The client independently refuses blocked or unconfirmed actions, even if the brain asks for them.
- Guide mode never clicks or types.
- The brain listens on `127.0.0.1` only and authenticates the client with a per-session token that never touches disk.

See [docs/SAFETY.md](docs/SAFETY.md) for the full rules and threat model.

## Architecture

```
protocol/skyfall-protocol.v1.json   versioned JSON schema for all message types
brain/                              Python 3.12: planner loop, safety gate,
                                    task runner, provider adapters, loopback WS server
client/                             Rust workspace + Tauri 2 Windows shell
  crates/skyfall-protocol           Rust message types + dependency-free validator
  crates/skyfall-core               coordinate conversion + client-side safety
  crates/skyfall-input              InputInjector trait, SendInput, smooth glide, chords
  crates/skyfall-capture            monitor enumeration + DXGI Desktop Duplication
  crates/skyfall-uia                Windows UI Automation reader
  crates/skyfall-audio              WASAPI capture, RNNoise, earshot VAD,
                                    embedded candle Whisper, SAPI TTS
  crates/app-tauri                  Tauri shell: tray, hotkey, overlay, kill switch,
                                    brain client, voice threads, UI + cursor pack
installer/                          MSI / NSIS / portable packaging
docs/                               architecture, safety, running, animations, providers
```

The client and brain validate every protocol message against the same versioned JSON schema. Action coordinates are pixels in the image space of the referenced frame; the client maps them to virtual-screen and per-monitor DPI coordinates before injection.

## Development and testing

From the repository root (PowerShell):

```powershell
# Python brain
& brain\.venv\Scripts\python.exe -m pytest brain/tests -q
& brain\.venv\Scripts\python.exe -m ruff check brain/src brain/tests
& brain\.venv\Scripts\python.exe -m mypy brain/src/skyfall/protocol.py brain/src/skyfall/server.py

# Rust client
cd client
cargo check --workspace --all-targets
cargo test --workspace
cargo build --release -p skyfall-app
```

Or use the [`justfile`](justfile):

```powershell
just test        # Python + Rust test suites
just check       # fast Rust compile check
just lint        # ruff + clippy
just typecheck   # mypy on the protocol/server
just build       # release build
```

Current status: **189 Python tests** and the full Rust workspace suite pass. CI runs both on Windows.

## Build the installers

```powershell
# Tauri MSI + NSIS + portable zip (requires the Tauri CLI/bundler toolchain)
pwsh installer/package.ps1

# Standalone NSIS setup EXE (no Tauri CLI needed)
pwsh installer/build-setup.ps1
```

The installers bundle a self-contained brain sidecar, so end users do not need Python or `SKYFALL_BRAIN_CMD`. See [installer/README.md](installer/README.md).

## Repository layout

| Path | Contents |
|---|---|
| `protocol/` | `skyfall-protocol.v1.json`, the shared message contract |
| `brain/` | Python planner, safety gate, task runner, providers, key manager, tests |
| `client/` | Rust workspace and Tauri desktop shell |
| `client/crates/skyfall-audio/assets/` | Embedded Whisper tiny.en weights, tokenizer and mel filters |
| `client/crates/app-tauri/ui/cursor-pack/` | 14 animated cursor states + gallery + manifest |
| `installer/` | Packaging scripts, NSIS setup, wizard artwork |
| `docs/` | Architecture, safety, running, animations and provider guides |
| `assets/` | README illustration |

## License

MIT. See [LICENSE](LICENSE). Embedded Whisper weights and code are MIT licensed by OpenAI; Candle is MIT or Apache-2.0. See [`client/crates/skyfall-audio/assets/README.md`](client/crates/skyfall-audio/assets/README.md).
