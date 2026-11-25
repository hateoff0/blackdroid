# 0004 – Instance window drawn by bdroid-shell (Smithay)

- **Status:** accepted (S3 NVIDIA glibc-shim cell passed; shell v0 live; Mesa and angle/native cells open)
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
input (F11 fullscreen, hotkeys, keymapper → `wl_touch`), and renders the sidebar/overlay
panels in-process (ADR-0005). Built in stages (v0 basic window, v1 features).
`display.mode = direct` (client talks to the host compositor) remains as a mode and
as the fallback.

### Dependency

The shell builds against `smithay 0.7.0` with `backend_winit`, `desktop`,
`renderer_gl`, and `wayland_frontend`. One scoped fork is pinned for relative pointer
motion — the winit backend drops `DeviceEvent::MouseMotion` — see ADR-0025. Smithay's
non-optional `cgmath` dependency is unmaintained (RUSTSEC-2026-0196); `deny.toml`
carries a scoped ignore until a release drops it.

### Window scaling

`display.scale` selects how the fixed Android surface maps into the window:

- `fit` (default since 2026-11-25): uniform scale, preserving the Android aspect ratio;
  letterbox or pillarbox bars fill the remainder. No distortion; bars are compositor output,
  not extra guest work.
- `stretch`: fill the window, allowing a non-uniform scale. This is the Waydroid/direct-mode
  behaviour; the aspect ratio may change when the window is dragged.
- `native`: no resampling; the Android surface is shown at its logical size, with black
  around it when the window is larger.

New instances default to `fit`; existing files keep their stored scale, and `stretch` stays
one flag away for users who prefer filling the window. All three are runtime choices, not
instance-mode choices; F11 and resize work in each.
The shell picks the cheapest correct blit path for the chosen mode; whether `fit`/`native`
uses less GPU than `stretch` is measured, not assumed.

### Full-ui guest mode

Every instance is prepared with `waydroid.active_apps=Waydroid` in the instance's
`waydroid.cfg [properties]` (and therefore `waydroid_base.prop`), including
`display.mode=direct`. With Waydroid's default `waydroid.background_start=true`, hwcomposer
otherwise starts in closed mode (`active_apps=none`), destroys its calibration window and
never presents a frame. Full-ui mode creates the real window on the first framebuffer
target and keeps presenting the whole Android display; the guest's own window titles are
not used. Direct mode keeps that full-ui target but lets the guest create its window on the
inherited host compositor instead of the shell.

### S3 result (2026-11-13)

Gate passes for the NVIDIA glibc-shim cell. Upstream Smithay `anvil --winit` (the reference
compositor, not product code) served the guest on its own Wayland socket. A 1280×720@75,
240 dpi guest booted with `--gpu-mode glibc-shim`, rendered its display in the anvil window,
and accepted pointer input. The guest allocated its display buffer with
`zwp_linux_buffer_params_v1.create_immed(..., 1280, 720, 0x34324241, 0)` — `AB24`
(`ABGR8888`), modifier `0` (`LINEAR`) — although anvil advertised NVIDIA block-linear
modifiers; anvil imported and presented it (`wp_presentation_feedback.presented`).

Two gaps were confirmed in the reference compositor, and both are `bdroid-shell` work:

- anvil does not scale the fixed guest surface on window resize; the host window border
  simply covers the Android content. `display.scale` is the fix.
- the guest cursor surface follows the host fractional scale (anvil advertises 120), so the
  pointer grows over the Android area. The shell pins the guest output scale instead.

Open cells: Mesa host (none available) and `angle`/`native` GPU modes (they need the
`nvidia-prolapse` vendor image; `create --gpu-mode angle` refused the official vendor image).
They stay verification items, not v0 blockers: v0 consumes the same `AB24`/`LINEAR` path the
glibc-shim cell proved.

### Shell v0 result (2026-11-15)

`bdroidd` spawned the per-instance shell, the guest joined its socket, and the window showed
live Android frames at 1280×720; pointer input, F11 and resize worked. The guest buffer was
`AB24` with an NVIDIA block-linear modifier, imported by the GLES renderer. Keymap overlays
and in-shell panels remain v1 work.

## Consequences

- The headline UX ("window like BlueStacks") is ours to build: scale, letterbox,
  resize, keymap overlays all live in one process we control.
- We own a compositor: protocol surface, NVIDIA dmabuf edge cases (R3 — compare
  compositing vs forwarding, Sommelier precedent), window/rotate stability (R12).
- Keymap input path is `wl_touch` injection (D6); fallback scrcpy-over-ADB shares
  the same mapping engine.
- No `unsafe` exception is needed: the display lives in `Rc<RefCell<_>>` and is
  dispatched from a calloop fd source, so the upstream `get_mut` pattern is avoided.

## Alternatives

- **Fork weston/sway** — heavy general-purpose codebases, not narrow, rebase burden.
- **direct mode only** — works today, no scaling, no in-window sidebar; the fallback.
- **X11 session** — not a target (D-scope), worse NVIDIA path.
