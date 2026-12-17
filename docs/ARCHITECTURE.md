# Skyfall Architecture

Three loosely coupled parts:

1. **Brain** (Python 3.12) — planner, safety gate, task list, provider adapters.
   Runs as a local WebSocket server bound to `127.0.0.1` only, random port,
   per-session token.
2. **Windows client** (Rust, Tauri 2 shell) — screen capture, input injection,
   overlay, tray, hotkeys, microphone capture.
3. **Protocol** — `protocol/skyfall-protocol.v1.json`, versioned JSON schema
   validated on both sides (Python: `jsonschema`; Rust: the in-house validator
   in `skyfall-protocol`, tested against the same file).

## Discovery + auth

1. Client spawns the brain process.
2. Brain prints exactly one JSON line to stdout:

   `{"skyfall": "ready", "proto": 1, "port": <int>, "token": "<43 chars>"}`

   The token never touches disk.
3. Client connects to `ws://127.0.0.1:<port>`.
4. First message MUST be `hello(role=client, token=...)`. Anything else →
   `error(auth_failed)` + close.
5. Brain replies `hello(role=brain, session_id, limits, provider)`.

## Brain internals

```
server.py     loopback WS server, token auth, schema validation, dispatch
planner.py    BrainSession: wire messages <-> TaskRunner events
tasks.py      TaskRunner: ONE action at a time, limits, timeouts, confirm flow
safety.py     SafetyGate: safe | needs_confirmation | blocked, rule ids
providers/    gemini, openai-compatible (OpenAI/OpenRouter/Groq/LM Studio),
              anthropic, ollama; factory by name
credentials.py Windows Credential Manager (keyring) with env fallback
```

The loop: `transcript` starts a task → client sends `frame` → provider returns
one `Decision` → the safety gate classifies it → `action_request` (or
`confirm_request` first) → client executes and replies `action_result` → new
frame → repeat until done, a limit trips, or the user stops.

Limits (announced in `hello`): max steps, task timeout, per-step timeout,
"screen unchanged" strike count. The kill switch (`stop(kill_switch)`)
cancels everything instantly.

## Client internals

```
skyfall-protocol  wire types for all 12 messages + schema validator
skyfall-core      coordinate conversion + client-side safety enforcement
skyfall-input     InputInjector trait; SendInput impl; smooth glide; chords
skyfall-capture   ScreenCapturer trait; monitor enumeration + DXGI duplication
skyfall-uia       UiaReader trait; COM control-view walk; pattern driving
skyfall-audio     AudioSource/Transcriber/Tts traits; WASAPI; whisper.cpp; SAPI
app-tauri         Tauri shell: tray, hotkey, overlay, kill switch, brain client
```

Every Win32 call sits behind a trait (`ScreenCapturer`, `InputInjector`,
`UiaReader`, `AudioSource`, `Transcriber`, `Tts`) with fakes for tests.

Client-side defenses (independent of the brain): refuses `blocked` and
unconfirmed `needs_confirmation`, refuses password/UAC categories outright,
enforces Guide mode (overlay actions only), and rejects any action whose
`frame_id` is not the latest frame it sent.

## Coordinates

Action `x`/`y` are pixels in the **image space** of the referenced `frame_id`.
The client maps image px → virtual-screen px via `frame.origin` and
`frame.size_px / image dimensions`, then handles per-monitor DPI
(Per-Monitor-V2 process; physical px everywhere on the input side).
See `skyfall-core::coords` (`image_to_virtual`, `monitor_at`,
`physical_to_logical`, `convert`) and its tests for mixed-DPI setups.

## Voice

Push-to-talk (global hotkey) → WASAPI capture → PCM s16le/16 kHz/mono →
`audio_chunk` → brain. STT: whisper.cpp CLI locally (offline, model supplied
by the user) or a cloud provider. VAD ends the utterance. TTS (SAPI) is
optional and off by default.

## Safety

See `docs/SAFETY.md`. The gate is mandatory in the brain; the client enforces
its own subset as defense in depth; on-screen text is untrusted data and can
never change the task or the rules.

## Build

`justfile`: `test`, `check`, `lint`, `format`, `build`, `package`.
CI: `.github/workflows/ci.yml` (Windows runners).
