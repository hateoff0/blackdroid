# 0004 – Instance window drawn by bdroid-shell (Smithay)

- **Status:** accepted (conditional on gate S3)
- **Date:** 2026-10-20
- **Decisions:** D4, D6
- **Gate:** S3 — Smithay shell on Mesa and NVIDIA

## Context

When `persist.waydroid.width/height` is set, the stock Waydroid client ignores the
host window size: fixed Android resolution + free window scaling can only be done by
the compositor. Smithay already covers what we need (xdg/layer protocols,
relative-pointer, `wl_touch`). The NVIDIA dmabuf import path is known to be sharp
(EGL imports external textures only as LINEAR upstream).

## Decision

`bdroid-shell` is our Smithay-based compositor, one per instance: it is the
Wayland server for the Waydroid client session, draws the scaled window, handles
input (F11 fullscreen, hotkeys, keymapper → `wl_touch`), and hosts sidebar/overlay
webview windows (ADR-0005). Built in stages (v0 basic window, v1 features).
`display.mode = direct` (client talks to the host compositor) remains as a mode and
as the fallback.

### Window scaling

`display.scale` selects how the fixed Android surface maps into the window:

- `stretch` (default): fill the window, allowing a non-uniform scale. This is the
  Waydroid/direct-mode behaviour the user preferred; the aspect ratio may change when the
  window is dragged.
- `fit`: uniform scale, preserving the Android aspect ratio; letterbox or pillarbox bars
  fill the remainder. No distortion; bars are compositor output, not extra guest work.
- `native`: no resampling; the Android surface is shown at its logical size, with black
  around it when the window is larger.

All three are runtime choices, not instance-mode choices; F11 and resize work in each.
The shell picks the cheapest correct blit path for the chosen mode; whether `fit`/`native`
uses less GPU than `stretch` is measured, not assumed.

## Consequences

- The headline UX ("window like BlueStacks") is ours to build: scale, letterbox,
  resize, keymap overlays all live in one process we control.
- We own a compositor: protocol surface, NVIDIA dmabuf edge cases (R3 — compare
  compositing vs forwarding, Sommelier precedent), window/rotate stability (R12).
- Keymap input path is `wl_touch` injection (D6); fallback scrcpy-over-ADB shares
  the same mapping engine.
- `unsafe_code` will likely need a justified exception for the EGL/dmabuf module —
  future ADR if taken.

## Alternatives

- **Fork weston/sway** — heavy general-purpose codebases, not narrow, rebase burden.
- **direct mode only** — works today, no scaling, no in-window sidebar; the fallback.
- **X11 session** — not a target (D-scope), worse NVIDIA path.
