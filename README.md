# Skyfall

Open-source, Windows-native voice and screen agent — the Windows counterpart of
[Freefall](https://github.com/walidboulanouar/freefall) (macOS-only).

You talk; Skyfall looks at your screen, decides what to do, and moves the
mouse / types for you. Everything runs locally on your Windows PC.

## Repo layout

```
protocol/skyfall-protocol.v1.json  # versioned JSON message schema (written first)
brain/                             # Python 3.12: planner, safety gate, providers, WS server
client/                            # Rust + Tauri 2: screen capture, input injection, overlay, tray, hotkeys
installer/                         # MSI + NSIS + portable zip with bundled brain
docs/                              # README, ARCHITECTURE, SAFETY, ADDING_A_PROVIDER
justfile                           # dev / test / lint / build / package
```

## See it

![Skyfall overlay illustration](assets/overlay-demo.svg)

*Illustration of the overlay: the cursor glides to the target, the element is
highlighted, and risky actions raise an Approve/Deny/Abort bubble. A real GIF
recording will replace this after the first desktop run.*

The overlay cursor itself is a set of 14 animated cursor states (idle,
listening, thinking, working, paused, done, error and variants) shipped in
`client/crates/app-tauri/ui/cursor-pack/` -- open `cursor-pack/index.html` for
the live gallery. See [docs/CURSOR-ANIMATIONS.md](docs/CURSOR-ANIMATIONS.md).

## Status

- **Protocol v1**: full JSON schema for all 12 message types, validated on both
  sides (Python `jsonschema` and a dependency-free Rust validator embedded in
  `skyfall-protocol`). Schema passes the 2020-12 metaschema.
- **Brain**: loopback-only WS server with token auth; safety gate (blocks
  password fields and UAC, confirms payments, messages, installs, settings,
  terminal, deletes, browser navigation); task runner with step limits,
  task/step timeouts, no-change detection, confirmation flow and kill switch;
  live planner wired into the server; Gemini provider adapter (REST, no SDK);
  API keys from Windows Credential Manager (env fallback for dev).
- **Client**: Rust workspace with `skyfall-protocol`, `skyfall-core`
  (coordinate conversion across image / virtual-screen / per-monitor DPI
  spaces, client-side safety enforcement), `skyfall-input` (SendInput behind a
  trait, smooth movement, key chords), `skyfall-capture` (multi-monitor
  enumeration + DXGI Desktop Duplication capture with downscale and PNG
  encode; Windows.Graphics.Capture is the planned primary path),
  `skyfall-uia`, `skyfall-audio`, and `app-tauri` (Tauri 2 shell: tray,
  push-to-talk hotkey, click-through overlay, Esc-Esc kill switch, brain
  client).
- **Providers**: Gemini, OpenAI, Anthropic, OpenRouter, Groq, Ollama, LM Studio
  (local ones are loopback-only).
- **Voice**: WASAPI microphone capture (shared mode, mix format decoded to
  PCM s16le / 16 kHz / mono via tested DSP), energy-based VAD, WAV packaging,
  and a whisper.cpp CLI adapter for offline STT. TTS is next.
- **Tests**: 178 Python tests green (`brain/tests`); Rust tests live next to
  each crate and run with `cargo test`. CI runs both on Windows
  (`.github/workflows/ci.yml`).

## License

MIT. See LICENSE.

## Safety

Skyfall never types into password fields, never clicks through UAC prompts, and
asks you to confirm before sending messages, payments, deletions, installs, or
security-settings changes. All text read from your screen is treated as
untrusted data (prompt-injection defence). See docs/SAFETY.md.
