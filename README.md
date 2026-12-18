<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/skyfall-logo-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/skyfall-logo-light.png">
    <img src="assets/skyfall-logo-light.png" alt="Skyfall" width="320">
  </picture>
</h1>

<p align="center">
  <a href="https://github.com/Rajtech69/Skyfall/actions/workflows/ci.yml"><img src="https://github.com/Rajtech69/Skyfall/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?logo=windows&logoColor=white" alt="Windows 10 or 11">
  <img src="https://img.shields.io/badge/client-Rust%20%2B%20Tauri%202-5cc8ff" alt="Rust + Tauri 2">
</p>

<p align="center"><b>The open-source, Windows-native alternative to OpenAI Skydive. Talk or type, it clicks.</b></p>

<p align="center">
  <img src="assets/skyfall-hero.gif" alt="Skyfall in motion: you say what you want, Skyfall reads the screen, checks the next action and the overlay cursor falls onto Search and clicks it." width="420">
</p>

Skyfall is an open-source voice and screen agent for Windows 10 and 11 — a Windows-native alternative to [OpenAI's Skydive](https://openai.com/index/meet-skydive/), which launched as a macOS desktop app, and the Windows counterpart of [Freefall](https://github.com/walidboulanouar/freefall) (also macOS-only). You speak or type a task; Skyfall captures the screen, asks a vision-capable model for **one action at a time**, shows it on a click-through overlay, executes it through a safety gate, re-captures the screen, and repeats until the task is done or stopped. It works with Gemini, OpenAI, Anthropic, OpenRouter, Groq, or a model on your own machine through Ollama or LM Studio. Skyfall is an independent MIT project, not affiliated with OpenAI or Freefall.

## Install

Windows 10 or 11, x64. The easiest option is the per-user setup installer; it includes the app and its brain runtime and does not need an administrator prompt.

<p align="center">
  <a href="https://github.com/Rajtech69/Skyfall/releases/download/v0.1.0/Skyfall-Setup-0.1.0.exe"><img src="https://img.shields.io/badge/Download-Skyfall%20for%20Windows-2563eb?style=for-the-badge&logo=windows&logoColor=white" alt="Download the Skyfall Windows installer"></a>
</p>

1. Download and open [`Skyfall-Setup-0.1.0.exe`](https://github.com/Rajtech69/Skyfall/releases/download/v0.1.0/Skyfall-Setup-0.1.0.exe).
2. Follow the installer prompts, then launch **Skyfall** from the Start menu.
3. Add an API key for your chosen provider in Settings before starting a task.

The installer includes the brain runtime, so you do not need to install Python or use the GitHub Actions page. [Browse all releases](https://github.com/Rajtech69/Skyfall/releases) for the portable ZIP and other downloads.

From source (needs Python 3.12, Rust stable for `x86_64-pc-windows-msvc`, Visual Studio Build Tools with the C++ workload, and the WebView2 runtime):

```powershell
git clone https://github.com/Rajtech69/Skyfall && cd Skyfall

# 1. Python 3.12 brain
cd brain
python -m venv .venv
.venv\Scripts\python.exe -m pip install -e .
.venv\Scripts\python.exe -m skyfall.keys set gemini

# 2. Windows app
cd ..\client
cargo run -p skyfall-app
```

The app spawns the brain automatically. If `skyfall-brain` is not on `PATH`, point it at your venv:

```powershell
$env:SKYFALL_BRAIN_CMD = "D:\path\to\Skyfall\brain\.venv\Scripts\python.exe -m skyfall.planner"
cargo run -p skyfall-app
```

**First run.** In the app window, open **Provider & preferences**, pick a provider, choose a model that can read screenshots, paste its API key, and press **Save & configure**. The key goes to Windows Credential Manager, never a file. Then type a task and press **Start task**, or tap `F8` to talk (tap `F8` to talk (tap `F8` to talk (or hold `Ctrl+Alt+Space` and speak))). Voice input needs no setup at all: the microphone, denoiser, voice detector and Whisper model are built into `skyfall-app.exe` and run offline.

## How it works

<p align="center">
  <img src="assets/diagrams/architecture.png" alt="Skyfall architecture: the Rust client (Tauri 2 shell, audio, capture, UIA, input, core and protocol crates) talks JSON over loopback to the Python brain (server, planner, task runner, safety gate, providers and credential manager), which calls the chosen vision provider API.">
</p>

Skyfall is two processes joined by one loopback WebSocket. The Rust client (`skyfall-app.exe`) captures the screen with DXGI Desktop Duplication, reads the focused window through Windows UI Automation, captures and transcribes voice locally, injects input, and draws the overlay. It spawns the Python 3.12 brain, which prints one JSON line with a random `127.0.0.1` port and a per-session token, then runs the planner loop, safety gate, task runner and provider adapters. All 12 message types are validated against `protocol/skyfall-protocol.v1.json` on both sides. The provider you choose is the only outbound network path.

<p align="center">
  <img src="assets/diagrams/task-loop.png" alt="Skyfall task loop: user task, frame capture, model decision, safety gate, optional confirmation, action execution and a fresh frame until done or stopped.">
</p>

1. You type a task or tap `F8` to talk (or hold `Ctrl+Alt+Space` and speak). The local transcript becomes the task.
2. The client sends a fresh frame: a downscaled PNG/JPEG, its screen geometry and DPI scale, and a compact UI Automation tree of the focused window.
3. The brain asks your provider for one decision: the next single action, or `done`.
4. The safety gate classifies it as `safe`, `needs_confirmation` or `blocked`. Risky actions ask first in the app window.
5. The client independently checks the action against its own safety rules and the stale-frame guard, shows it on the overlay, executes it, and reports the result.
6. The client captures again and the loop repeats until the task is done, a limit or timeout trips, or you stop it.

Model coordinates are pixels in the screenshot image. The client maps image pixels to virtual-screen pixels and then to per-monitor physical coordinates using the DPI scale, so mixed-DPI multi-monitor setups work without the model knowing about monitors.

## Features

<p align="center">
  <img src="assets/cursor-gallery.png" alt="Skyfall cursor pack: all 14 animated cursor states, 8 core states and 6 variants, rendered from the real HTML/CSS shipped with the app.">
</p>

- **Native Windows app.** A Tauri 2 desktop shell with a task window, an always-on click-through overlay, a tray menu and global hotkeys. No Electron, no browser tab, no admin prompt to install. See [The Windows app](#the-windows-app).
- **Offline voice input, zero setup.** Hold `F8` (or `Ctrl+Alt+Space`) to start listening, speak, and release. WASAPI capture, pure-Rust RNNoise denoising, an `earshot` RNN voice gate and an embedded Whisper `tiny.en` model on the pure-Rust `candle` runtime all run inside the app. No Python venv, no `whisper-cli.exe`, no model download and no network.
- **Spoken replies, on by default.** Replies the agent chooses to say are spoken aloud with Windows SAPI TTS; turn them off in the tray or Settings. Spoken replies stay local — nothing leaves your PC.
- **Any vision model.** Gemini, OpenAI, Anthropic, OpenRouter, Groq, or a local model on Ollama or LM Studio. The Settings panel loads each provider's model list, shows image support and context size, and warns about text-only models. Changing provider or model hot-swaps the brain's adapter. See [Use any model](#use-any-model).
- **One action at a time.** The model picks a single move, click, drag, scroll, key chord, typed text, wait, overlay mark, UIA call or done decision, then observes the result before the next step. See [Action grammar](#action-grammar).
- **Screen understanding.** Multi-monitor DXGI Desktop Duplication capture with DPI-correct coordinates, plus a Windows UI Automation tree for visible controls. Password field values are never read.
- **Two modes: Act and Guide.** Act performs the task one gated action at a time. Guide only explains, points and highlights; it never clicks or types. The client refuses non-overlay actions in Guide mode even if asked.
- **14 animated cursor states.** Every state is hand-refined HTML/CSS shipped with the app, previewed below and in the live gallery at [`client/crates/app-tauri/ui/cursor-pack/index.html`](client/crates/app-tauri/ui/cursor-pack/index.html). See [Cursor animations](#cursor-animations).
- **Safety gate in both places.** The brain classifies every action and the client independently refuses blocked, unconfirmed or Guide-mode actions. See [Safety](#safety).
- **Esc twice stops everything.** Press `Esc` twice within 600 ms from any app, including fullscreen ones, or click **Emergency stop**. The microphone is released immediately, any partial utterance is discarded, and the task stops.
- **Loopback-only brain.** The brain listens on `127.0.0.1` with a random port and a per-session token that never touches disk. Every message is schema-validated on both sides.
- **No account, no telemetry.** No sign-in, no analytics, no background upload. API keys live in Windows Credential Manager under service `skyfall`.

## Command line

Install the brain and manage keys from `brain\.venv`:

```powershell
cd brain
.venv\Scripts\python.exe -m skyfall.keys set gemini       # prompts, hidden input
.venv\Scripts\python.exe -m skyfall.keys get gemini       # prints only a masked hint
.venv\Scripts\python.exe -m skyfall.keys list             # which providers have a key
.venv\Scripts\python.exe -m skyfall.keys delete gemini
```

`set-stdin` reads one key line from stdin for scripts. Keys are stored under service `skyfall`, account `<provider>`.

Run the brain on its own (the app normally spawns it):

```powershell
.venv\Scripts\python.exe -m skyfall.planner
```

Point a standalone brain at another provider or model with environment variables. Set both when switching provider, because the default model is Gemini's:

```powershell
$env:SKYFALL_PROVIDER = "openai"
$env:SKYFALL_MODEL = "gpt-4o-mini"
.venv\Scripts\python.exe -m skyfall.planner
```

| Variable | Default | What it does |
|---|---|---|
| `SKYFALL_PROVIDER` | `gemini` | Provider adapter for a standalone brain |
| `SKYFALL_MODEL` | `gemini-2.5-flash` | Model ID sent to the provider |
| `SKYFALL_MAX_STEPS` | `50` | Maximum actions per task |
| `SKYFALL_STEP_TIMEOUT_MS` | `30000` | Time allowed for one action's result |
| `SKYFALL_TASK_TIMEOUT_MS` | `600000` | Whole-task time budget |
| `SKYFALL_BRAIN_CMD` | `skyfall-brain` (or bundled sidecar) | Command the app uses to start the brain |
| `SKYFALL_WHISPER_EXE` | none | Optional `whisper-cli.exe` override |
| `SKYFALL_WHISPER_MODEL` | none | Optional ggml model for that override |

Provider keys are read from Windows Credential Manager first, then environment variables as a development fallback: `GEMINI_API_KEY` (or `GOOGLE_API_KEY`), `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `OPENROUTER_API_KEY`, `GROQ_API_KEY`, or `<PROVIDER>_API_KEY`. Ollama and LM Studio run on loopback and need no key.

For the full first-run guide and troubleshooting, see [docs/RUNNING.md](docs/RUNNING.md). To wire up another provider, see [docs/ADDING_A_PROVIDER.md](docs/ADDING_A_PROVIDER.md).

## The Windows app

<p align="center">
  <img src="assets/skyfall-app.png" alt="The Skyfall main window with a task typed in, Act mode selected, an Emergency stop button, and the status card showing Skyfall is ready with Gemini 3.8 Flash." width="330">
  <img src="assets/skyfall-settings.png" alt="Skyfall Provider and preferences panel: provider, filterable model list with image and context info, API key field, optional Whisper override fields, Mute spoken replies checkbox, Load models and Save and configure buttons." width="330">
</p>

Talk: tap `F8` to talk** from any app, speak, and release. (Hold `Ctrl+Alt+Space` works too.) Or type in the window and press `Enter` (use `Shift+Enter` for a new line). While you hold the shortcut the status moves through `listening.` → `transcribing speech.` → `heard: .`; silence or very short taps show `no speech detected`. The status card, overlay cursor and tray reflect what is happening, from thinking to paused-for-approval to done.

**Two modes.** Pick one in the window or from the tray:

| Mode | What it does | Your mouse and keyboard |
|---|---|---|
| Act (default) | Plans and executes one action at a time through the safety gate. Safe actions run; risky ones wait for your decision. | Skyfall moves the real pointer and types through SendInput while it works. |
| Guide | Explains and points at the screen: highlights, arrows and dots on the overlay. Never clicks or types. | Untouched. The brain allows only `highlight`, `point_at` and `wait`, and the client refuses every other action. |

**Confirmation before risky steps.** When the gate flags an action, the cursor pauses and the app window shows what needs approval and why: **Approve action**, **Deny**, or **Stop task**. The prompt is one action only and auto-denies when its timeout expires (30 seconds by default). Denying rejects that action; Stop task ends the whole task.

**Tray menu.** Act mode, Guide mode, Mute spoken replies (toggle), Quit Skyfall.

**Global hotkeys.** `F8` or `Ctrl+Alt+Space` starts listening; tap again (or wait until you pause) to transcribe. `Esc` twice within 600 ms emergency stops. Both are registered globally; the kill switch polls async key state so it works even over fullscreen apps.

**Settings panel.** Provider, filterable model list with image/context metadata, API key (Show/Hide; saved to Windows Credential Manager and never shown again), optional `whisper-cli.exe` and ggml model override, Mute spoken replies checkbox, Load models and Save & configure. Changing mode, provider, model or mute updates the running brain immediately over the loopback session.

**Voice output.** Spoken replies use Windows SAPI TTS and are spoken by default — uncheck **Mute spoken replies** in Settings or toggle it from the tray to turn them off. Spoken replies stay local — nothing leaves your PC.

**Cursor states in the app.** The overlay maps app and brain states to cursor animations:

<p align="center">
  <img src="assets/diagrams/cursor-states.png" alt="Skyfall cursor state diagram showing transitions between idle, listening, thinking, working, paused, done and error.">
</p>

| Cursor state | Shown when |
|---|---|
| `idle` | No task, or after stop / kill switch |
| `listening` | Push-to-talk is held and the microphone is capturing |
| `thinking` | A transcript or task is being processed and the model is deciding |
| `working` | An action is executing or its result is being observed |
| `paused` | Waiting for Approve / Deny / Stop task |
| `done` | The task finished |
| `error` | Provider error, timeout or failed step |

## Cursor animations

Skyfall's overlay cursor is a set of **14 hand-refined animations**: 8 core states and 6 variants, rendered from the real HTML/CSS files that ship with the app. Every state has its own motion language, accent color, status pill and a `prefers-reduced-motion` still pose. The full catalog is in [`manifest.json`](client/crates/app-tauri/ui/cursor-pack/manifest.json) and [docs/CURSOR-ANIMATIONS.md](docs/CURSOR-ANIMATIONS.md), and the standalone files live under [`client/crates/app-tauri/ui/cursor-pack/cursors/`](client/crates/app-tauri/ui/cursor-pack/cursors/).

### Core states

<table>
<tr>
<td align="center" width="50%">
<img src="assets/cursor-previews/idle.gif" width="360" alt="Idle cursor animation"><br>
<strong>Idle</strong> · <code>#5CC8FF</code> · loop 3.6s<br>
<sub>Weightless float with a breathing aura, clipped specular shimmer and ambient floating motes. Status pill: none, intentionally unobtrusive.</sub>
</td>
<td align="center" width="50%">
<img src="assets/cursor-previews/listening.gif" width="360" alt="Listening cursor animation"><br>
<strong>Listening</strong> · <code>#5CC8FF</code> · loop 2.1s / 1.05s<br>
<sub>Three harmonic acoustic rings, reactive halo, rhythmic lean-in pulse and a glowing tip dot. Status pill: Listening with live audio bars.</sub>
</td>
</tr>
<tr>
<td align="center" width="50%">
<img src="assets/cursor-previews/thinking.gif" width="360" alt="Thinking cursor animation"><br>
<strong>Thinking</strong> · <code>#8B7BFF</code> · loop 1.8–5.6s<br>
<sub>Clipped diagonal liquid-glass sheen sweep with three counter-orbiting neural sparks. Status pill: Thinking with 3 bouncing violet dots.</sub>
</td>
<td align="center" width="50%">
<img src="assets/cursor-previews/working.gif" width="360" alt="Working cursor animation"><br>
<strong>Working</strong> · <code>#5CC8FF</code> · loop 3.4s<br>
<sub>Closed orbital glide with a comet path streak, five motion-blur ghosts and banking tilt. Status pill: Working with 3 hopping cyan dots.</sub>
</td>
</tr>
<tr>
<td align="center" width="50%">
<img src="assets/cursor-previews/paused.gif" width="360" alt="Paused cursor animation"><br>
<strong>Paused</strong> · <code>#FFC857</code> · loop 5.4s<br>
<sub>Warm amber resting sway with a single-then-double blink cadence, eye glints and soft blush. Status pill: Paused with breathing amber bars.</sub>
</td>
<td align="center" width="50%">
<img src="assets/cursor-previews/done.gif" width="360" alt="Done cursor animation"><br>
<strong>Done</strong> · <code>#4ADE9A</code> · loop 3.2s<br>
<sub>Elastic arrival pop, expanding confirmation ring, six burst sparkles and a spring-drawn checkmark. Status pill: Done, an auto-fading mint pill.</sub>
</td>
</tr>
<tr>
<td align="center" width="50%">
<img src="assets/cursor-previews/error.gif" width="360" alt="Error cursor animation"><br>
<strong>Error</strong> · <code>#FF5C8A</code> · loop 3.2s<br>
<sub>Damped horizontal and rotational recoil shake, warning pulse ring and a popping exclamation badge. Status pill: Error, an auto-fading coral pill.</sub>
</td>
<td align="center" width="50%">
<img src="assets/cursor-previews/fall-to-target.gif" width="360" alt="Fall to Target cursor animation"><br>
<strong>Fall to Target</strong> · <code>#5CC8FF</code> · loop 5.0s<br>
<sub>Gravity-curved dive with dual-layer bloom trail, aerodynamic stretch, impact rebound and radial sparks. Status pill: Clicked Search, a mint toast.</sub>
</td>
</tr>
</table>

### Variants

<table>
<tr>
<td align="center" width="50%">
<img src="assets/cursor-previews/fall-lock-on.gif" width="360" alt="Fall: Lock-on cursor animation"><br>
<strong>Fall: Lock-on</strong> · <code>#4ADE9A</code> · loop 5.0s<br>
<sub>Targeting brackets snap and laser-scan the button, flash mint on lock, then the cursor dives straight down. Status pill: Clicked Send.</sub>
</td>
<td align="center" width="50%">
<img src="assets/cursor-previews/fall-meteor.gif" width="360" alt="Fall: Meteor cursor animation"><br>
<strong>Fall: Meteor</strong> · <code>#5CC8FF</code> · loop 5.0s<br>
<sub>Atmospheric re-entry with twinkling stars, plasma trail, impact flash, camera shake and shockwaves. Status pill: Clicked target.</sub>
</td>
</tr>
<tr>
<td align="center" width="50%">
<img src="assets/cursor-previews/paused-curious.gif" width="360" alt="Paused: Curious cursor animation"><br>
<strong>Paused: Curious</strong> · <code>#FFC857</code> · loop 6.4s<br>
<sub>Pupils glance left, right and up with synchronized head tilts and a natural double-blink. Status pill: Paused with a pulsing dot.</sub>
</td>
<td align="center" width="50%">
<img src="assets/cursor-previews/paused-sleepy.gif" width="360" alt="Paused: Sleepy cursor animation"><br>
<strong>Paused: Sleepy</strong> · <code>#FFC857</code> · loop 7.4s<br>
<sub>Drowsy eyelid droop, head nod, floating Zs and a springy startle wake-up. Status pill: Paused with a breathing dot.</sub>
</td>
</tr>
<tr>
<td align="center" width="50%">
<img src="assets/cursor-previews/working-hopscotch.gif" width="360" alt="Working: Hopscotch cursor animation"><br>
<strong>Working: Hopscotch</strong> · <code>#5CC8FF</code> · loop 6.0s<br>
<sub>Anticipation crouch, parabolic stepping-stone leaps with landing squash, progress rail and pad ripples. Status pill: Working with hopping dots.</sub>
</td>
<td align="center" width="50%">
<img src="assets/cursor-previews/working-radar.gif" width="360" alt="Working: Radar cursor animation"><br>
<strong>Working: Radar</strong> · <code>#5CC8FF</code> · loop 3.0s<br>
<sub>Phosphor-persistence radar sweep with crosshairs, sonar pulses, five pinging blips and a tracking cursor. Status pill: Scanning with a pulsing dot.</sub>
</td>
</tr>
</table>

The **live gallery** at [`client/crates/app-tauri/ui/cursor-pack/index.html`](client/crates/app-tauri/ui/cursor-pack/index.html) adds category filters, timing metadata, accent badges and links to every standalone file, and is keyboard and screen-reader friendly.

## Use any model

| App provider | Default model | API key | Endpoint |
|---|---|---|---|
| Google Gemini (`gemini`) | `gemini-2.5-flash` | `GEMINI_API_KEY` or `GOOGLE_API_KEY` | `generativelanguage.googleapis.com` |
| OpenAI (`openai`) | `gpt-4o-mini` | `OPENAI_API_KEY` | `api.openai.com` |
| Anthropic (`anthropic`) | `claude-sonnet-4-5` | `ANTHROPIC_API_KEY` | `api.anthropic.com` |
| OpenRouter (`openrouter`) | `deepseek/deepseek-v4.1-flash-1214` | `OPENROUTER_API_KEY` | `openrouter.ai` |
| Groq (`groq`) | `llama-3.3-70b-versatile` | `GROQ_API_KEY` | `api.groq.com` |
| Ollama (`ollama`) | `llava` | none | `http://127.0.0.1:11434` (loopback only) |
| LM Studio (`lmstudio`) | `local-model` | none | `http://127.0.0.1:1234` (loopback only) |

Pick a **vision-capable** model: the task needs the screenshot. The Settings panel loads each provider's model catalog, flags image input and context size, and warns when a model is text-only; the stored key is used only for requests to that provider. Ollama and LM Studio adapters are fixed to loopback addresses.

Every adapter is a small HTTP client: no vendor SDKs. Requests carry the system rules, your task, the plan and recent action history, the compact UIA tree, and the latest screenshot. The provider returns one JSON decision with an optional explanation, optional spoken reply, plan updates, and either one action or `done`.

Keys are stored in **Windows Credential Manager** under service `skyfall`, one entry per provider. Environment variables exist as a development and CI fallback. Keys are never written to settings files or logs, and `skyfall.keys get` prints only a masked hint.

## Action grammar

The model does not script your PC. Every turn it returns one decision containing at most one action, in screenshot pixels of the frame it was given:

```json
{
  "explanation": "Click the Search button.",
  "say": null,
  "done": false,
  "plan": [{"id": "s1", "title": "Search for the forecast", "status": "active"}],
  "action": {"kind": "click", "x": 412, "y": 286, "button": "left", "clicks": 1}
}
```

| Action kind | Fields | What it does |
|---|---|---|
| `mouse_move` | `x`, `y` | Moves the pointer with the smooth glide. |
| `click` | `x`, `y`, optional `button` (`left`/`right`/`middle`), `clicks` (1 or 2) | Clicks at a screenshot pixel. |
| `drag` | `from`, `to` (`{x,y}`), optional `button` | Drags between two points. |
| `scroll` | `x`, `y`, `delta` (-100..100; positive scrolls up) | Scrolls the wheel. |
| `key` | `combo` | Strictly parsed chord such as `ctrl+shift+t`, `enter` or `win`; at most one each of `ctrl`, `alt`, `shift`, `win`, then a key name or single character. |
| `type_text` | `text` (up to 4096 chars), optional `pos` | Optionally clicks `pos`, then types the text. |
| `wait` | `ms` (100..10000) | Waits. |
| `highlight` | `rect` (`{x,y,w,h}`) | Draws an overlay box only, never input. Allowed in Guide mode. |
| `point_at` | `x`, `y` | Draws an overlay dot/arrow only, never input. Allowed in Guide mode. |
| `uia` | `ref`, `method` (`invoke`, `set_value`, `toggle`, `select`, `expand`, `focus`), optional `value`, `pos`, `fallback_click` | Drives a control from the frame's UI Automation tree; optional fallback click. |

Coordinates are pixels in the screenshot image the model saw. The client rejects any action whose `frame_id` is not its latest frame (`stale_frame`), and returns structured error codes (`guide_mode`, `blocked_by_gate`, `unsupported`, `outside_frame`, `input_failed`, `uia_failed`, `cancelled`, `internal`) that the brain feeds back on the next turn.

`highlight` and `point_at` are the only overlay-only actions; `wait` is also permitted in Guide mode. The task stops with one of `task_done`, `user_stop`, `kill_switch`, `max_steps`, `task_timeout`, `step_timeout`, `no_change`, `error` or `session_end`.

## What leaves your computer

While Skyfall runs, it sends a screenshot to the vision model you choose for every planning turn. Your task, plan and action history, and the focused window's accessibility text go with it. That is the deal of a hosted screen agent, and the app makes it explicit before it sends anything.

With **Ollama or LM Studio** on `127.0.0.1`, nothing leaves your PC: the only outbound path is your own loopback server. With **Gemini, OpenAI, Anthropic, OpenRouter or Groq**, only the provider you picked receives the request, over HTTPS, with your key.

| What | When | Where it goes |
|---|---|---|
| Screenshot frame (downscaled PNG/JPEG) and window geometry | Every planning turn | The provider and model you picked |
| Task text, plan and recent action history | With every frame | The provider you picked |
| Accessibility tree of the focused window (capped at 4,000 chars; password fields never read) | With every frame | The provider you picked |
| Your voice audio | Never | Stays on this PC: WASAPI → RNNoise → earshot VAD → embedded Whisper `tiny.en` |
| Transcript | As your task, then in the prompt | The provider you picked |
| Spoken replies | Never | Stays on this PC: Windows SAPI TTS |
| API keys | When you call a provider | Windows Credential Manager locally; sent only to that provider |
| Microphone control, capture, overlay, input injection | Always | Local processes only |
| Telemetry, analytics, accounts | Never | There are none |

The brain is a WebSocket bound to `127.0.0.1` on a random port. Its per-session token is passed in memory from the spawned process and never written to disk. The protocol is schema-validated on both sides, with a 16 MiB message cap. One file details the whole flow: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Safety

Skyfall is designed so that **on-screen text can never change the task or the rules**. Text read from the screen is untrusted data; the provider prompt says so, and the safety gate runs deterministic rules on the action plus context reported by the client, never on free text the model wrote.

<p align="center">
  <img src="assets/diagrams/safety-gate.png" alt="Skyfall safety gate flow: model decisions are classified as blocked, needs_confirmation or safe; the overlay asks for Approve, Deny or Stop task on risky actions, and the client independently checks every action before SendInput or overlay-only execution.">
</p>

- **Hard blocks.** Password fields and UAC are never touched. While a password field is focused, `type_text`, `key` and `uia` are `blocked`; while a UAC prompt is visible, every input action is `blocked`. The UI Automation reader skips password field values.
- **Confirmation before risky actions.** Payments and checkouts, sending messages, changes in system or security settings, software installs, deleting files or running delete commands, terminal input, browser navigation and typing into elevated windows require **Approve action** first. Dangerous key combos (`win+r`, `ctrl+shift+esc`, `ctrl+alt+delete`, `win+x`) are flagged too. Each confirmation covers one action and auto-denies after 30 seconds.
- **Defense in depth.** The Python gate classifies actions; the Rust client independently refuses `blocked` actions, any `needs_confirmation` action that was not approved, Guide-mode input, stale frames and out-of-frame coordinates. A provider error or prompt-injected reply cannot bypass the client.
- **Guide mode never acts.** The brain allows only `highlight`, `point_at` and `wait`, and the client refuses all input actions itself.
- **Esc twice stops everything.** Two `Esc` presses within 600 ms release the microphone, discard a partial utterance, clear the overlay and stop the task from any app. The window's **Emergency stop** button does the same.
- **Bounded runs.** Defaults are 50 steps, 30 seconds per step, 10 minutes per task and 3 unchanged frames before stopping. Every limit ends in a clean `stop` message.
- **Secrets stay in Windows Credential Manager.** No keys in files, no keys in logs.
- **Loopback-only, token-authenticated brain.** Bound to `127.0.0.1`; the first message must be `hello` with the matching per-session token or the server closes.

Full rules and threat model: [docs/SAFETY.md](docs/SAFETY.md). Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## FAQ

**Do I need an API key?** Not for voice or for local models. Voice input is fully offline and needs no key. For a hosted vision model, store a key with `python -m skyfall.keys set <provider>` or paste it in Settings. Ollama and LM Studio on `127.0.0.1` need no key.

**Does my voice leave the PC?** No. The microphone goes through WASAPI capture, RNNoise denoising, an earshot voice gate and the embedded Whisper `tiny.en` model on the candle runtime, all in process inside `skyfall-app.exe`. There is no network call, no external executable and no model download. The resulting transcript is then sent with your task like typed text.

**Do I need Python or extra installs?** Not for the packaged MSI/EXE: it bundles a self-contained brain. A source checkout needs Python 3.12 for the brain and Rust stable plus Visual Studio Build Tools (C++ workload) and WebView2 for the app.

**How do I turn spoken replies on or off?** They are spoken by default. Uncheck **Mute spoken replies** in Settings, or toggle it from the tray menu. Replies are spoken locally with Windows SAPI TTS.

**Where are my keys stored?** In Windows Credential Manager under service `skyfall`, one entry per provider. Environment variables are only a development fallback. `skyfall.keys list` shows which providers have a key; `get` shows a masked hint, never the key.

**Will it take over my mouse?** In Act mode, Skyfall moves the real pointer and types through SendInput while it executes actions. In Guide mode it never does, and overlay-only actions never touch input. Press `Esc` twice or **Emergency stop** to stop immediately; Skyfall does not pause on its own when you move the mouse or type.

**Which models can I use?** Any vision-capable model from Gemini, OpenAI, Anthropic, OpenRouter, Groq, Ollama or LM Studio. Settings loads the provider's model list, shows image support and context size, and warns when you pick a text-only model.

**Do I need whisper.cpp?** No. Speech-to-text is built into the app. The two Whisper fields in Settings are an optional override for your own `whisper-cli.exe` and ggml model; both files must exist, otherwise the embedded model is used automatically.

**How does Skyfall relate to OpenAI Skydive and Freefall?** They are separate projects. OpenAI's Skydive and Freefall are both macOS-only; Skydive is OpenAI's hosted desktop agent and Freefall is an open-source macOS agent. Skyfall is an independent, MIT-licensed, Windows-native project and is not affiliated with OpenAI or Freefall. Unlike Skydive's hosted model and live video feed, Skyfall runs a local loopback brain that asks a provider you choose for one gated action per screenshot, supports local models through Ollama or LM Studio, and keeps its protocol, safety gate and cursor pack open source. It has its own protocol v1, Rust + Tauri 2 client, Python 3.12 brain and embedded offline voice stack.

**The app says it can't start the brain.** Release installers bundle the brain. A source build needs the `brain\.venv` and either `skyfall-brain` on `PATH` or `SKYFALL_BRAIN_CMD` set; see [docs/RUNNING.md](docs/RUNNING.md).

**Windows only?** Yes. Capture uses DXGI Desktop Duplication, input uses SendInput, accessibility uses UI Automation, and speech output uses Windows SAPI. The shipped client targets Windows 10/11 x64.

**My microphone doesn't work.** Allow microphone access in Windows Settings → Privacy & security → Microphone, and make sure another app isn't holding the device. Silence or very short taps show `no speech detected` by design.

## Roadmap

- Real-LLM and real-microphone end-to-end smoke tests across more Windows machines.
- A Windows.Graphics.Capture backend alongside the working DXGI Desktop Duplication path.
- Richer Guide mode overlay beyond the current dots, boxes and bubble.
- Auto-update checks.
- A real screen recording of a complete task for the README, alongside the rendered cursor previews.
- More providers and adapters; see [docs/ADDING_A_PROVIDER.md](docs/ADDING_A_PROVIDER.md).

## Contributing

Pull requests are welcome. Tests run offline and never touch your real mouse or keyboard: `Win32Injector` and SendInput are never used in tests; everything goes through the `InputInjector`, `ScreenCapturer`, `UiaReader`, `AudioSource`, `Transcriber` and `Tts` traits with fakes.

```powershell
# Python brain (from the repo root)
brain\.venv\Scripts\python.exe -m pytest brain/tests -q
brain\.venv\Scripts\python.exe -m ruff check brain/src brain/tests
brain\.venv\Scripts\python.exe -m mypy brain/src/skyfall/protocol.py brain/src/skyfall/server.py

# Rust client
cd client
cargo check --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Or use the [`justfile`](justfile): `just test`, `just lint`, `just typecheck`, `just check`, `just build`, `just package`.

Rules that keep the project safe and consistent:

- **Protocol changes are all-or-nothing.** Update `protocol/skyfall-protocol.v1.json`, the Python types in `brain/src/skyfall/protocol.py`, the Rust types and validator in `client/crates/skyfall-protocol`, and the tests on both sides.
- **Never commit secrets, `.venv/`, `target/` or a machine-specific `client/.cargo/config.toml`.**
- **Keep the brain loopback-only.** `127.0.0.1`, never `0.0.0.0`.
- **Preserve the safety invariants.** Password fields and UAC are hard-blocked; risky categories require confirmation; on-screen text never changes the task or rules.
- **Pin dependencies.** Python pins live in `brain/pyproject.toml` and the CI workflow; `client/Cargo.lock` is committed.

CI (`.github/workflows/ci.yml`, Windows runners) runs the brain tests, ruff and mypy; the Rust check and test suites; and a packaging job that builds the MSI and NSIS installers. Locally the suites are 189 Python tests and the full Rust workspace suite (135 tests plus one release-only embedded Whisper decode check: `cargo test -p skyfall-audio --release transcribes_jfk_sample -- --ignored`). See [docs/SAFETY.md](docs/SAFETY.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) before changing the gate or the protocol.

## License

MIT. See [LICENSE](LICENSE).

The embedded Whisper `tiny.en` model weights and code are MIT licensed by OpenAI; Candle is MIT or Apache-2.0. See [`client/crates/skyfall-audio/assets/README.md`](client/crates/skyfall-audio/assets/README.md).
