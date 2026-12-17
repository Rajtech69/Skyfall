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

```mermaid
flowchart LR
    subgraph Client["Windows client — skyfall-app.exe"]
        UI["Tauri UI + overlay"]
        Hotkey["Hotkeys + tray"]
        Audio["skyfall-audio<br/>capture · VAD · STT · TTS"]
        Capture["skyfall-capture + UIA"]
        Input["skyfall-input + skyfall-core"]
        RustProto["skyfall-protocol"]
        WSClient["Brain client"]
    end

    subgraph Brain["Brain — Python 3.12"]
        Server["server.py<br/>loopback WS + token auth"]
        Planner["planner.py"]
        Tasks["tasks.py — TaskRunner"]
        Gate["safety.py — SafetyGate"]
        Providers["providers/*"]
        Creds["credentials.py"]
    end

    Schema[("skyfall-protocol.v1.json")]
    Model[("Vision provider API")]

    Hotkey --> Audio
    UI --> WSClient
    Audio --> WSClient
    Capture --> WSClient
    WSClient <-->|"WebSocket 127.0.0.1"| Server
    Server --> Planner --> Tasks
    Tasks --> Gate
    Planner --> Providers --> Model
    Creds --> Providers
    Tasks -->|"action_request / confirm_request"| RustProto --> Input
    RustProto --> UI
    Schema -.-> RustProto
    Schema -.-> Server
```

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

```mermaid
sequenceDiagram
    autonumber
    participant Client as skyfall-app.exe
    participant Brain as BrainSession + TaskRunner
    participant Gate as SafetyGate
    participant Provider as Vision provider

    Client->>Brain: transcript or task
    Brain->>Client: frame_request
    Client->>Brain: frame(frame_id, image, origin, size_px)
    Brain->>Provider: decision request
    Provider-->>Brain: Decision (one action or done)
    Brain->>Gate: classify(decision)
    alt blocked
        Gate-->>Brain: blocked
        Brain-->>Client: stop / error
    else needs_confirmation
        Gate-->>Brain: needs_confirmation
        Brain->>Client: confirm_request
        Client-->>Brain: confirm_response(approved)
        Brain->>Client: action_request
    else safe
        Gate-->>Brain: safe
        Brain->>Client: action_request
    end
    Client->>Brain: action_result(ok)
    Note over Brain: loop until done, limit, timeout or stop(kill_switch)
```

```mermaid
stateDiagram-v2
    [*] --> idle
    idle --> capturing: task / push-to-talk
    capturing --> transcribing: speech detected + released
    transcribing --> thinking: transcript
    transcribing --> idle: no speech / Esc Esc
    thinking --> acting: safe action_request
    thinking --> confirming: confirm_request
    acting --> observing: action_result
    observing --> thinking: next frame
    observing --> done: done decision
    confirming --> acting: approved
    confirming --> idle: denied / aborted / Esc Esc
    thinking --> error: provider / timeout failure
    acting --> error: execution failure
    error --> idle: dismissed or stopped
    done --> idle: next task
```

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
skyfall-audio     AudioSource/Transcriber/Tts traits; WASAPI; RNNoise
                  (nnnoiseless); RNN VAD (earshot); embedded Whisper tiny.en
                  (candle GGUF, compiled in); optional whisper.cpp CLI; SAPI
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
`nnnoiseless` RNNoise suppression (inside the WASAPI source) → `earshot` RNN
voice-activity gate (rejects silence, clicks and background noise) → on
release the embedded Whisper `tiny.en` Q8_0 GGUF runs locally through the
pure-Rust `candle` runtime on CPU → client sends a final `transcript` plus a
fresh `frame` to the brain.

```mermaid
flowchart LR
    PTT["Ctrl+Alt+Space"] --> WASAPI["WASAPI capture"]
    WASAPI --> PCM["PCM s16le 16 kHz mono"]
    PCM --> RN["nnnoiseless RNNoise"]
    RN --> VAD["earshot RNN VAD"]
    VAD -->|"speech + release"| STT["Embedded Whisper tiny.en<br/>candle CPU (GGUF in binary)"]
    VAD -->|"silence / tap"| NONE["no speech detected"]
    STT --> CHECK{"Cancelled by<br/>Esc Esc?"}
    CHECK -->|"yes"| DISCARD["Discard transcript"]
    CHECK -->|"no"| SEND["Transcript + fresh frame"]
    SEND --> BRAIN["BrainSession → TaskRunner"]
    BRAIN --> SAY["ActionRequest.say"]
    SAY --> SAPI["Windows SAPI ISpVoice"]
    ESC["Esc Esc"] -.-> WASAPI
    ESC -.-> STT
```

Everything for voice input (weights, tokenizer,
mel filters, config) is compiled into `skyfall-app.exe` under
`crates/skyfall-audio/assets/whisper-tiny-en/`; there is no Python, external
binary, model file or network step. If the user supplies and configures a
working `whisper-cli.exe` + model in Settings, that is used as an optional
override; otherwise the built-in model is always available. Empty/silent
recordings are ignored. The brain still accepts `audio_chunk` as a harmless
listening acknowledgement for older clients. Spoken replies use the built-in
Windows SAPI voice (`ISpVoice`), muted until enabled via the tray or Settings;
the SAPI worker speaks the decision's `say` / final summary when unmuted and
stays silent when muted.

## Safety

See `docs/SAFETY.md`. The gate is mandatory in the brain; the client enforces
its own subset as defense in depth; on-screen text is untrusted data and can
never change the task or the rules.

## Build

`justfile`: `test`, `check`, `lint`, `format`, `build`, `package`.
CI: `.github/workflows/ci.yml` (Windows runners).
