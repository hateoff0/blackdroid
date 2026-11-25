# 0005 – UI stack: Tauri launcher, egui in-shell panels

- **Status:** accepted (conditional on S4a/S4b), amended 2026-11-18 (split surfaces; the
  original Tauri-everywhere decision covered windows that cannot host a webview)
- **Date:** 2026-10-20 · **Amended:** 2026-11-18
- **Decisions:** D5, D9
- **Gate:** S4a — Tauri launcher on NVIDIA/Wayland; S4b — egui sidebar/overlay inside
  `bdroid-shell`

## Context

Three UI surfaces must feel like one product: the launcher, the in-window sidebar and the
HUD overlay. The launcher is a normal host window with a wizard, runtime cards, an image
catalog, settings, errors, en/ru and accessibility requirements. The sidebar and overlay
are drawn over the guest frame inside `bdroid-shell`; they must share its GL frame, input
path, fullscreen/resize behaviour and per-instance lifetime.

The original decision put all three on Tauri 2 + Vue 3 and made S4 "Tauri client inside
bdroid-shell on NVIDIA". That conflates two risks. WebKitGTK on the proprietary NVIDIA
driver can show blank windows, flicker or crash; `webkit2gtk-nvidia-quirk` (MIT, no
dependencies) mitigates that by setting `WEBKIT_DISABLE_DMABUF_RENDERER=1` on X11 and
Hyprland, `__NV_DISABLE_EXPLICIT_SYNC=1` on strict-sync Wayland compositors, and no
change on other Wayland sessions when `egl-wayland2` is active. That is a launcher risk,
not an embedding risk.

A Tauri webview is a separate GTK/WebKit toplevel. Stock Tauri 2 has no API to render it
into another process's surface or into `bdroid-shell`'s GL framebuffer. On Wayland the
host compositor positions and stacks toplevels; transient-for is a separate window, not an
in-window panel, and `xdg_popup`/`wlr-layer-shell` are not a persistent sidebar. Running
Tauri inside the shell process would also add a second event loop next to winit/calloop;
winit 0.30 already allows only one event loop per process (ADR-0035). A separate Tauri
process per instance would add a WebKit process tree per window.

## Decision

- **Launcher:** Tauri 2 + Vue 3 (Composition API, TS strict, Pinia, VueUse, shadcn-vue,
  Tailwind 4, vue-i18n, Bun). It is a separate `bdroid-desktop` process with a normal
  window, exactly two commands (`rpc`, `subscribe`) over `bdroid-client`, strict CSP, no
  remote content and no fs/shell plugins. Apply `webkit2gtk-nvidia-quirk` at the start of
  `main`, before Tauri initialises WebKit. The launcher owns the complex flows: first run,
  runtime manager, images, settings, instance details, error remedies.
- **In-window sidebar and overlay:** egui inside `bdroid-shell`, rendered in the shell's
  render pass and fed from its input path. The sidebar is a narrow toolbar strip that takes
  its own width and leaves the guest the remaining window area; the HUD/overlay may still
  draw over the guest. Keep them small: instance status, start/stop, keymap profile,
  FPS/notifications and quick actions. Complex configuration stays in the launcher. Use
  `smithay-egui` if it matches the pinned Smithay fork, otherwise `egui_glow` and a manual
  render pass. Share design tokens (colours, spacing, font) with the launcher through a
  generated file; do not try to share Vue components.
- **No WebKit in `bdroid-shell`.** The quirk sets process-wide environment variables; using
  it in the shell would also affect the compositor's EGL/explicit-sync path. Keep it in
  `bdroid-desktop`.

## Consequences

- One design system no longer covers all surfaces. The sidebar/overlay use the same tokens
  and font but not the same widgets; this is the recorded cost of keeping the in-window
  surfaces in the shell. Keep them visually simple.
- S4 splits into S4a (Tauri launcher on NVIDIA/Wayland: start ≤ ~1 s, RSS ≤ ~150 MB, no
  blank/flicker, resize/F11) and S4b (egui panel in the shell: renders over the guest,
  clicks do not leak to Android, F11/resize/focus loss, no visible frame regression at
  the host refresh). Both need live evidence before this ADR is unconditional.
- `bdroid-shell` is at 6019/5500 LOC (109%). The egui panel must stay small; if it grows,
  move it to a separate crate with its own budget (ADR-0022) instead of raising the shell
  budget silently.
- The launcher keeps the WebKit dependency and its RSS/startup cost; the shell does not.
  `bdroid-desktop` stays crash-isolated from the game; an egui panic would be in the shell
  process, so the panel code stays simple and tested.
- The quirk is a mitigation, not a guarantee. Pin its version, keep the documented env
  fallbacks, and run S4a on the target GPU/compositor. It is not a Tauri plugin and does
  not fix embedding.

## Alternatives

- **Tauri everywhere** — one web stack and one design system, but the sidebar/overlay
  become separate floating toplevels. On Wayland their position, stacking and focus belong
  to the host compositor; they do not clip to the game window or follow F11/resize
  reliably. A WebKit process tree per instance is also heavy. Rejected for the in-window
  requirement.
- **egui everywhere** — one Rust stack and no WebKit, but the launcher's wizard, cards,
  tables, i18n and accessibility would be custom widgets; the product design cost is
  higher than the two-stack cost. Kept as the fallback if S4a fails.
- **GTK4/libadwaita** — GNOME-shaped design language and the same NVIDIA nested risk; no
  shared web design system. Rejected in the original decision.
- **Qt/QML** — heavier and a third design language nobody maintains. Rejected in the
  original decision.

Amended 2026-11-25 (ADR-0050): the keymap button is no longer a placeholder. A modal 300 px
keymap editor and an input-transparent HUD live in the same egui surface. The editor replaces
the sidebar while open and is the one exception to "complex configuration stays in the
launcher", because marker placement needs the live guest viewport. `bdroid-panel` gets its
own budget of 3600 lines instead of the split suggested in the consequences above.
