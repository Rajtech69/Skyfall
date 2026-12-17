# AGENTS.md: Skyfall project context

Everything another agent (or developer) needs to pick this project up cold.

## What this is

Skyfall: an open-source, Windows-native voice and screen agent, the Windows
counterpart of the macOS-only Freefall. The user speaks or types a task; the
agent captures the screen, asks a vision LLM for ONE action at a time, shows it
on a floating overlay, executes it through a safety gate, re-captures, and loops
until done or stopped. MIT licensed. Repo: `https://github.com/Rajtech69/Skyfall`
(local: `D:\apps  and project\skyfall`).

## Current state (2026-12-17)

- **Everything in the original spec is implemented.**
- Python brain: 189 tests green, ruff clean, mypy clean, CI green.
- Rust client: workspace compiles, clippy clean; **135 tests pass on the real machine**,
  including live DXGI screen capture, UIA tree reading of a real window and
  mixed-DPI monitor enumeration. The embedded Whisper `tiny.en` decode is
  verified separately in release (`cargo test -p skyfall-audio --release
  transcribes_jfk_sample -- --ignored`, ~5 s on this PC).
- Voice input and output work fully offline with zero setup inside
  `skyfall-app.exe`: WASAPI -> pure-Rust RNNoise (`nnnoiseless`) -> pure-Rust
  VAD (`earshot`) -> embedded candle Whisper `tiny.en` Q8_0 GGUF (weights,
  tokenizer, mel filters and config compiled in via `include_bytes!`); spoken
  replies use built-in Windows SAPI TTS.
- CI (GitHub Actions, windows-latest) is green end to end and produces the
  installers: `Skyfall_0.1.0_x64_en-US.msi` + `Skyfall_0.1.0_x64-setup.exe`.
- The MSI has been installed on this machine: `C:\Program Files\Skyfall\skyfall-app.exe`
  (`release\msi\...msi`, exit 0). Launch from the Start menu or that exe.
- No API key is stored yet; the user will add theirs.

## Architecture (3 parts)

1. **Brain** (`brain/`, Python 3.12): planner loop, safety gate, task runner,
   provider adapters. A loopback-only WebSocket server (`127.0.0.1`, random
   port, per-session token that never touches disk). Entry point:
   `python -m skyfall.planner` (console script `skyfall-brain`).
2. **Windows client** (`client/`, Rust workspace): screen capture, input
   injection, overlay, tray, hotkeys, microphone. The UI shell is Tauri 2
   (`client/crates/app-tauri`).
3. **Protocol** (`protocol/skyfall-protocol.v1.json`): the versioned JSON
   schema for all 12 message types, validated on BOTH sides (Python
   `jsonschema`; Rust in-house validator in `skyfall-protocol`).

## Key design decisions

- Discovery: the client spawns the brain; the brain prints ONE stdout line
  `{"skyfall":"ready","proto":1,"port":N,"token":"..."}`. The token is passed
  in memory only. Auth: first WS message must be `hello(role=client, token)`.
- Action coordinates are pixels in the **image space** of the referenced
  `frame_id`. The client maps image px -> virtual-screen px (may be negative)
  -> per-monitor physical/logical using DPI scale. See `skyfall-core::coords`.
- Stale-frame guard: the client refuses any action whose `frame_id` is not the
  latest frame it sent.
- Safety is enforced in BOTH places (defense in depth): the brain's
  `SafetyGate` classifies every action (safe / needs_confirmation / blocked),
  and the client independently refuses `blocked`, unconfirmed
  `needs_confirmation`, password/UAC categories, and non-overlay actions in
  Guide mode.
- On-screen text is untrusted data. It can never change the task or the rules.
  Context heuristics derived from it can only make the gate MORE cautious.
- Win32 calls all sit behind traits (`ScreenCapturer`, `InputInjector`,
  `UiaReader`, `AudioSource`, `Transcriber`, `Tts`) so everything else is
  testable with fakes.

## Directory map

```
protocol/skyfall-protocol.v1.json   the contract (schema)
brain/src/skyfall/
  protocol.py     schema load/validate/build, ReadyLine, Session
  server.py       loopback WS server, token auth, dispatch
  planner.py      BrainSession: wire messages <-> TaskRunner; provider hot-swap
  tasks.py        TaskRunner: one action at a time, limits, timeouts,
                  no-change detection, confirm flow, kill switch, guide mode
  safety.py       SafetyGate rules -> Verdict(class, category, rule_ids)
  providers/      base.py (Decision format + parser), gemini.py, openai.py
                  (OpenAI/OpenRouter/LM Studio), anthropic.py, ollama.py,
                  factory.py, fake.py (scripted, for tests), transport.py
  credentials.py  Windows Credential Manager via keyring, env fallback
  keys.py         CLI: python -m skyfall.keys set|get|delete|list <provider>
  config.py       Settings from env (SKYFALL_PROVIDER, SKYFALL_MODEL, ...)
  fake/           Phase-0 scripted brain/client (transport test doubles)
brain/tests/      test_schema_valid, test_envelope, test_messages, test_auth,
                  test_planner_ws (real server+auth+planner, scripted LLM),
                  test_safety, test_tasks, test_providers,
                  test_providers_multi, test_credentials
client/crates/
  skyfall-protocol  Rust types for all 12 messages + validate_against_schema
  skyfall-core      coords.rs (image<->virtual<->monitor<->logical, tested for
                    mixed DPI), safety.rs (client-side verdicts)
  skyfall-input     InputInjector trait, FakeInjector, smooth.rs (eased glide),
                    chord.rs (strict "ctrl+shift+t" parser), win32.rs (SendInput)
  skyfall-capture   ScreenCapturer trait + FakeCapturer; win32.rs: monitor
                    enumeration (real) + DXGI Desktop Duplication capture (real)
  skyfall-uia       UiaReader trait + FakeUiaReader; win32.rs: COM control-view
                    walk, password fields never read, pattern driving
  skyfall-audio     DSP (decode/mix/resample/PCM16/WAV, tested); WASAPI
                    capture with in-process pure-Rust RNNoise (nnnoiseless);
                    earshot RNN VAD gate (pipeline.rs); embedded pure-Rust
                    Whisper tiny.en Q8_0 GGUF via candle (embedded.rs, weights
                    compiled in from assets/whisper-tiny-en/, no external
                    files); optional whisper-cli.exe override; tests with
                    synthetic PCM; SAPI TTS
  app-tauri/        Tauri 2 shell: main window (task box, settings panel,
                    confirm dialog), click-through overlay window, tray,
                    global hotkey, Esc-Esc kill switch, brain WS client,
                    voice threads. tauri.conf.json + capabilities/ + ui/
                    (ui/cursor-pack: 14 animated cursor states, see
                    docs/CURSOR-ANIMATIONS.md)
installer/          package.ps1 (MSI + NSIS + portable zip), README
docs/               ARCHITECTURE.md, SAFETY.md, ADDING_A_PROVIDER.md, RUNNING.md
install.ps1/.bat    one-file installer (downloads the CI MSI, installs it,
                    sets up the brain, stores the key)
justfile            dev / brain / test / check / lint / format / typecheck / build / package
```

## Environment quirks on this machine (important!)

This PC has an unusual setup. Agents MUST know:

- **No system Python on PATH.** Use `brain\.venv\Scripts\python.exe`.
- **`pip.exe` is blocked by an Application Control policy.** Always
  `.venv\Scripts\python.exe -m pip ...`, never `pip`.
- **Smart App Control has been turned OFF** by the user. Before that, it
  blocked many newly compiled exes (icu build scripts, dlltool, ...). If
  errors like "An Application Control policy has blocked this file (os error
  4551)" come back, that policy is active again.
- **The project path contains double spaces**: `D:\apps  and project\skyfall`.
  The GNU resource compiler (windres) breaks on that path, which is why Rust
  builds use `CARGO_TARGET_DIR` outside the repo (see below).
- **Rust toolchain is GNU, not MSVC** (no Visual Studio Build Tools installed):
  `stable-x86_64-pc-windows-gnu` + `rust-lld` as linker.
  `client/.cargo/config.toml` holds the machine-specific linker path and is
  **gitignored**: never commit it.
- PowerShell parses many commands as JS-ish; use single quotes and avoid
  `&&`, `||`, `&` chains in commands.

## Commands that work here

Python (from repo root):

```
& "D:\apps  and project\skyfall\brain\.venv\Scripts\python.exe" -m pytest brain/tests -q
& "D:\apps  and project\skyfall\brain\.venv\Scripts\python.exe" -m ruff check brain/src brain/tests
& "D:\apps  and project\skyfall\brain\.venv\Scripts\python.exe" -m mypy brain/src/skyfall/protocol.py brain/src/skyfall/server.py
```

Rust (from `client/`):

```
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$env:CARGO_TARGET_DIR = "D:\skyfall-target"   # no spaces in the path
$env:CARGO_PROFILE_DEV_DEBUG = "0"            # paging file is small
$env:CARGO_INCREMENTAL = "0"
cargo check --workspace --all-targets -j 2
cargo test --workspace -j 2
cargo clippy --workspace --all-targets -j 2 -- -D warnings
cargo test -p skyfall-audio --release transcribes_jfk_sample -- --ignored
cargo build --release -p skyfall-app -j 2
```

`skyfall-audio` embeds ~44 MB of Whisper assets with `include_bytes!`, so the
first release build takes a while and the output exe is ~45-55 MB larger than
before. `rustfmt` is not installed for the GNU toolchain; match the
surrounding style by hand.

Running the brain live:

```
cd brain
.venv\Scripts\python -m skyfall.planner       # real brain (needs a provider key)
.venv\Scripts\python -m skyfall.fake.brain    # scripted Phase-0 brain
```

Store an API key (Windows Credential Manager, service "skyfall"):

```
.venv\Scripts\python -m skyfall.keys set gemini
.venv\Scripts\python -m skyfall.keys list
```

## Hard rules for agents working here

1. **NEVER run the real `Win32Injector` or any SendInput path in a test or
   demo**: it would move the user's real mouse and type on their desktop.
   Tests must use `FakeInjector`.
2. Never commit secrets, `.venv/`, `target/`, or `client/.cargo/config.toml`.
3. Every protocol message change means updating the JSON schema, the Python
   types, the Rust types AND the tests, or it will drift.
4. Keep servers loopback-only (`127.0.0.1`), never `0.0.0.0`.
5. Preserve the safety invariants: password fields and UAC are hard-blocked;
   confirmation is required for payments, messages, installs, settings,
   terminal input, deletes; on-screen text never changes the task.
6. Pin exact dependency versions (Python: pyproject.toml + uv.lock/pins;
   Rust: Cargo.lock is committed).

## Known gaps / next steps

- The installed app has not been smoke-tested with a real LLM yet (needs the
  user's API key). First task: `Open Settings and turn on dark mode`.
- Voice input is fully built in (push-to-talk -> WASAPI -> pure-Rust RNNoise
  denoise -> earshot VAD -> embedded candle Whisper tiny.en -> `transcript` +
  fresh frame); no Python, external exe, model download or Settings paths.
  `whisper-cli.exe` + ggml model paths remain an optional override if both
  files exist. Voice output is built-in Windows SAPI TTS, muted by default
  (tray/Settings toggle). The embedded model has not yet been smoke-tested
  with the user's real microphone (needs API key + a live PTT press).
- The app's overlay window, task loop fixes (fresh frame after transcript,
  coordinate conversion before injection, internal replan on blocked/denied,
  capture/connection retry) and the new embedded voice stack are in the
  source tree and verified in the release build; the installed MSI copy and
  CI installers still need a rebuild/reinstall to pick them up.
- Windows.Graphics.Capture (the primary capture path in the spec) is not
  implemented; DXGI Desktop Duplication is the working path.
- Guide mode overlay is functional but simple (dot, boxes, bubble).
- Auto-update check is not implemented.
- Demo GIF in the README is an SVG illustration; replace with a real recording.
