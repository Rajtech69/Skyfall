# Cursor Animations

Skyfall's overlay cursor is a set of 14 hand-refined HTML/CSS animations:
8 core states and 6 variants. Each state has its own motion language and a
reduced-motion still pose.

Location: `client/crates/app-tauri/ui/cursor-pack/`
- `cursors/cursor-<state>.html`: one standalone animation per state
- `cursors/variants/*.html`: alternate takes on working / paused / fall
- `manifest.json`: machine-readable catalog (accent colors, durations, sizes)
- `index.html`: live gallery, open it in a browser to see everything side by side

The app's overlay (`ui/overlay.html`) embeds the state file in an `<iframe>`
and switches `src` on the `overlay-state` event. Cursor pages were made
transparent (body background removed) so they composite over the desktop.

## State mapping (brain/app -> cursor)

```mermaid
stateDiagram-v2
    [*] --> idle
    idle --> listening: push-to-talk held
    listening --> thinking: transcript sent
    listening --> idle: no speech / Esc Esc
    thinking --> working: safe action runs
    thinking --> paused: needs confirmation
    thinking --> error: provider / timeout failure
    working --> thinking: action result observed
    working --> paused: needs confirmation
    working --> done: task finished
    working --> idle: Esc Esc / stop
    paused --> working: Approve
    paused --> idle: Deny / Abort / Esc Esc
    done --> idle: settle
    error --> idle: dismiss / stop
```

| Cursor state | Shown when |
|---|---|
| `idle` | no task, or after stop / kill switch |
| `listening` | push-to-talk held (mic capturing) |
| `thinking` | transcript received, model deciding |
| `working` | action executing / observing the result |
| `paused` | waiting for your Approve / Deny / Abort |
| `done` | task finished |
| `error` | provider error, timeout, or failed step |

## Complete animation reference

| State / Variant | File | Accent | Loop | Status Pill | Motion Details |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Idle** | `cursor-idle.html` | `#5CC8FF` | 3.6s | None (intentionally unobtrusive) | Weightless float with breathing radial aura, clipped specular shimmer, and ambient floating motes. |
| **Listening** | `cursor-listening.html` | `#5CC8FF` | 2.1s / 1.05s | Listening (live mini audio-bar equalizer) | Three staggered harmonic acoustic rings, reactive halo, rhythmic lean-in pulse, and glowing tip dot. |
| **Thinking** | `cursor-thinking.html` | `#8B7BFF` | 1.8s – 5.6s | Thinking (3 bouncing violet dots) | Clipped diagonal liquid-glass sheen sweep across the cursor body with three counter-orbiting neural sparks. |
| **Working** | `cursor-working.html` | `#5CC8FF` | 3.4s | Working (3 hopping cyan dots) | Closed orbital glide with a glowing comet path streak, five graduated motion-blur ghosts, and banking tilt. |
| **Paused** | `cursor-paused.html` | `#FFC857` | 5.4s | Paused (breathing amber pause bars) | Warm amber resting sway with natural single-then-double blink cadence, specular eye glints, and soft blush. |
| **Done** | `cursor-done.html` | `#4ADE9A` | 3.2s | Done (auto-fading mint confirmation pill) | Elastic arrival squash-and-stretch pop, expanding confirmation ring, 6 burst sparkles, and spring-drawn checkmark. |
| **Error** | `cursor-error.html` | `#FF5C8A` | 3.2s | Error (auto-fading coral alert pill) | Damped horizontal + rotational recoil shake, warning pulse ring, and popping exclamation badge. |
| **Fall to Target** | `cursor-fall-to-target.html` | `#5CC8FF` | 5.0s | Clicked Search (spring-up mint toast) | Gravity-curved dive with dual-layer bloom trail, aerodynamic stretch, impact squash-rebound, radial sparks, and tactile button sweep. |
| **Fall: Lock-on** | `variants/fall-lockon.html` | `#4ADE9A` | 5.0s | Clicked Send (mint confirmation toast) | Corner targeting brackets snap and laser-scan the button, flash mint on lock, cursor pulls back in anticipation, then dives straight down. |
| **Fall: Meteor** | `variants/fall-meteor.html` | `#5CC8FF` | 5.0s | Clicked target (post-impact toast) | Steep atmospheric re-entry with twinkling starfield, dual-layer plasma trail, white-cyan impact flash, damped camera shake, debris sparks, and wide shockwaves. |
| **Paused: Curious** | `variants/paused-curious.html` | `#FFC857` | 6.4s | Paused (pulsing amber dot) | Expressive pupils with glints glance left, right, and upward with synchronized head tilts and a natural double-blink. |
| **Paused: Sleepy** | `variants/paused-sleepy.html` | `#FFC857` | 7.4s | Paused (sleep-synced breathing dot) | Two-stage drowsy eyelid droop and head nod with sinusoidal floating Zs followed by a springy startle wake-up. |
| **Working: Hopscotch** | `variants/working-hopscotch.html` | `#5CC8FF` | 6.0s | Working (3 hopping cyan dots) | Anticipation crouch, parabolic stepping-stone leaps with landing squash, a filling progress rail, and pad impact ripples. |
| **Working: Radar** | `variants/working-radar.html` | `#5CC8FF` | 3.0s | Scanning (pulsing cyan radar dot) | Phosphor-persistence radar sweep with crosshairs, sonar pulses, five angle-synced pinging blips, and a gently tracking center cursor. |

## Customization

- **Recolor**: each file defines `--c` on `.sf-cursor` or `.stage` alongside an
  inline SVG `<linearGradient>`.
- **Icon only**: delete the `<div class="pill">...</div>` node.
- **Reduced motion**: every file ships `@media (prefers-reduced-motion: reduce)`
  with a legible static pose.
- **Variants**: swap the file used for a state in `SIZES`/`setState` in
  `ui/overlay.html` (e.g. use `variants/paused-sleepy.html` for `paused`).

## Accessibility

The overlay iframe is `pointer-events: none` and never takes focus; the
animations themselves honor the OS reduced-motion setting.
