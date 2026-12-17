# Skyfall Cursor Animation Pack (Refined Edition)

A collection of **14 individually refined standalone HTML/CSS cursor animations** (8 core states + 6 variants). Each state has its own motion language and a tailored reduced-motion still pose; the larger scene animations also scale down cleanly in narrow previews. The gallery includes responsive filtering and keyboard-visible focus states.

## Quick Preview

Open **`index.html`** in any modern browser to view all 14 animations live side-by-side with category filters, accent color badges, timing metadata, and direct links to every standalone file. The filters are keyboard and screen-reader friendly.

## Folder Structure

```text
skyfall-cursor-animations/
├── index.html                    # Interactive live gallery of all 14 animations
├── README.md                     # Full documentation & integration guide
├── manifest.json                 # Machine-readable catalog of states, colors & timings
└── cursors/
    ├── cursor-idle.html
    ├── cursor-listening.html
    ├── cursor-thinking.html
    ├── cursor-working.html
    ├── cursor-paused.html
    ├── cursor-done.html
    ├── cursor-error.html
    ├── cursor-fall-to-target.html
    └── variants/
        ├── fall-lockon.html
        ├── fall-meteor.html
        ├── paused-curious.html
        ├── paused-sleepy.html
        ├── working-hopscotch.html
        └── working-radar.html
```

## Complete Animation Reference

| State / Variant | File | Accent | Loop | Status Pill | Motion Details |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Idle** | `cursors/cursor-idle.html` | `#5CC8FF` | 3.6s | None (intentionally unobtrusive) | Weightless float with breathing radial aura, clipped specular shimmer, and ambient floating motes. |
| **Listening** | `cursors/cursor-listening.html` | `#5CC8FF` | 2.1s / 1.05s | Listening (live mini audio-bar equalizer) | Three staggered harmonic acoustic rings, reactive halo, rhythmic lean-in pulse, and glowing tip dot. |
| **Thinking** | `cursors/cursor-thinking.html` | `#8B7BFF` | 1.8s – 5.6s | Thinking (3 bouncing violet dots) | Clipped diagonal liquid-glass sheen sweep across the cursor body with three counter-orbiting neural sparks. |
| **Working** | `cursors/cursor-working.html` | `#5CC8FF` | 3.4s | Working (3 hopping cyan dots) | Closed orbital glide with a glowing comet path streak, five graduated motion-blur ghosts, and banking tilt. |
| **Paused** | `cursors/cursor-paused.html` | `#FFC857` | 5.4s | Paused (breathing amber pause bars) | Warm amber resting sway with natural single-then-double blink cadence, specular eye glints, and soft blush. |
| **Done** | `cursors/cursor-done.html` | `#4ADE9A` | 3.2s | Done (auto-fading mint confirmation pill) | Elastic arrival squash-and-stretch pop, expanding confirmation ring, 6 burst sparkles, and spring-drawn checkmark. |
| **Error** | `cursors/cursor-error.html` | `#FF5C8A` | 3.2s | Error (auto-fading coral alert pill) | Damped horizontal + rotational recoil shake, warning pulse ring, and popping exclamation badge. |
| **Fall to Target** | `cursors/cursor-fall-to-target.html` | `#5CC8FF` | 5.0s | Clicked Search (spring-up mint toast) | Gravity-curved dive with dual-layer bloom trail, aerodynamic stretch, impact squash-rebound, radial sparks, and tactile button sweep. |
| **Fall: Lock-on** | `cursors/variants/fall-lockon.html` | `#4ADE9A` | 5.0s | Clicked Send (mint confirmation toast) | Corner targeting brackets snap and laser-scan the button, flash mint on lock, cursor pulls back in anticipation, then dives straight down. |
| **Fall: Meteor** | `cursors/variants/fall-meteor.html` | `#5CC8FF` | 5.0s | Clicked target (post-impact toast) | Steep atmospheric re-entry with twinkling starfield, dual-layer plasma trail, white-cyan impact flash, damped camera shake, debris sparks, and wide shockwaves. |
| **Paused: Curious** | `cursors/variants/paused-curious.html` | `#FFC857` | 6.4s | Paused (pulsing amber dot) | Expressive pupils with glints glance left, right, and upward with synchronized head tilts and a natural double-blink. |
| **Paused: Sleepy** | `cursors/variants/paused-sleepy.html` | `#FFC857` | 7.4s | Paused (sleep-synced breathing dot) | Two-stage drowsy eyelid droop and head nod with sinusoidal floating Zs followed by a springy startle wake-up. |
| **Working: Hopscotch** | `cursors/variants/working-hopscotch.html` | `#5CC8FF` | 6.0s | Working (3 hopping cyan dots) | Anticipation crouch, parabolic stepping-stone leaps with landing squash, a filling progress rail, and pad impact ripples. |
| **Working: Radar** | `cursors/variants/working-radar.html` | `#5CC8FF` | 3.0s | Scanning (pulsing cyan radar dot) | Phosphor-persistence radar sweep with crosshairs, sonar pulses, five angle-synced pinging blips, and a gently tracking center cursor. |

## Refinement notes

- **Individual motion:** Idle, listening, thinking, working, paused, done, error, and the four scene variants each retain a distinct motion identity instead of sharing a generic loop.
- **Reduced motion:** Every standalone file includes a static fallback that preserves the state cue (for example, a visible checkmark for Done and a visible target cursor for the fall scenes) without relying on animation.
- **Responsive scenes:** Fixed-coordinate scene compositions scale down at narrow widths so the full illustration stays visible in the gallery and on small screens.
- **Gallery access:** Category filters expose their pressed state to assistive technology, and controls have visible keyboard focus.

## Customization & Integration Tips

- **Recoloring:** Each file defines `--c` on `.sf-cursor` or `.stage` alongside an inline SVG `<linearGradient>` so you can retheme any state in seconds.
- **Status Pills:** Pills use `pointer-events: none` and are anchored bottom-right on standalone cursors so they never obstruct the click tip. Remove the `<div class="pill">...</div>` node if you want a pure icon-only state.
- **Accessibility:** Every file includes `@media (prefers-reduced-motion: reduce)` so users who prefer reduced motion see a clean static cursor without distracting loops.
