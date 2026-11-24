# 0032 – Headless instances render to an offscreen EGL target

- **Status:** accepted
- **Date:** 2026-11-16
- **Decisions:** D4 (shell), ADR-0022 (budgets), ADR-0031 (shell supervision)
- **Gate:** a live `display.mode=headless` instance answers ADB and has no host window

## Context

A Waydroid session always presents through a Wayland display. `display.mode=direct` relies on
the inherited host compositor, and `display.mode=shell` owns a host window. Neither fits an
instance that should run without a desktop: automation, CI, a remote ADB session, or a guest
whose UI is inspected with `screencap` only.

The guest does not need a visible window, but it does need a Wayland server and a renderer
that can import its dmabufs. Dropping the compositor entirely would make the guest lose its
display service; teaching Waydroid a null display would be a large upstream patch.

## Decision

Add `display.mode = "headless"` (wire value `headless`), selectable with
`bdroid create --mode headless` and `bdroid prepare --mode headless`.

- **Same shell crate.** `bdroid-shell` gets a `--headless` flag. It creates the same Wayland
  display, socket, seat, dmabuf global and output as window mode, but no winit window and no
  winit event source. The guest size is the host size: the viewport is 1:1.
- **Offscreen sink.** The renderer is a `GlesRenderer` on an EGL surfaceless display with a
  configless context. The output target is one persistent `Xrgb8888` `GlesTexture` at the
  guest resolution. Each frame goes through the existing `OutputDamageTracker` into that
  texture and is dropped; nothing is submitted. The texture keeps its contents, so after the
  first full frame the tracker may use the previous frame as its base.
- **Input v1 is ADB-only.** Headless mode does not load keymaps, start the gamepad source,
  connect the relative-pointer helper or run the foreground-profile monitor. The daemon does
  not pass those arguments. The seat still exists for clients that require one.
- **Guest preparation.** `instance.prepare` writes `waydroid.active_apps=Waydroid` for every
  mode. Shell and headless composite the whole Android display themselves; direct presents
  the same full-ui target on the inherited host compositor, which is the only way hwcomposer
  creates a window at all.
- **Supervision unchanged.** The daemon supervises a headless shell like a window shell; an
  unrequested exit stops the instance (ADR-0031). There is no window-close event in headless
  mode.
- **Unsafe exception.** EGL display, context and renderer creation are `unsafe` in Smithay.
  The workspace lint changes from `forbid` to `deny`, and only
  `crates/bdroid-shell/src/shell/graphics.rs::surfaceless_renderer` carries
  `#[allow(unsafe_code)]` with a safety comment. Every other crate and function stays under
  the deny level.
- **Budget.** `bdroid-shell` rises from 4000 to 5500 production lines. It was 5780 before this
  change and is 5942 after it, so the new budget is 108 % used, in line with `bdroid-core` and
  `bdroid-cli`. The 150 % CI failure threshold moves from 6000 to 8250; the remaining shell
  work has about 2300 lines before CI fails. A later split should bring the crate back under
  budget.

## Proof

- Host smoke test: `bdroid-shell --headless --socket bdroid-test --width 640 --height 360`
  with a private `XDG_RUNTIME_DIR` started, selected `PLATFORM_SURFACELESS_MESA`, created an
  OpenGL ES 3.2 renderer, bound a 640×360 offscreen texture and created the socket. No guest,
  session or ADB was involved.
- `bdroidd`: a headless shell is started with `--headless` and without `--keymap`,
  `--profiles`, `--pointer-socket` or `--foreground`, and no foreground monitor is started.
- `bdroid-rootd`: `active_apps` is kept for `shell`, `headless` and `direct`.
- `cargo clippy --workspace --all-targets -- -D warnings` is clean.

The live gate is open: a real headless instance must boot, answer ADB and present a frame
that `screencap` can read. The smoke test proves the EGL path, not the guest.

## Consequences

- A headless instance has no host window and no host input. Control is ADB plus whatever the
  guest exposes; a later input transport can reuse the seat.
- Headless needs a working EGL surfaceless platform and a GLES-capable renderer. Initialization
  fails with an explicit error instead of falling back to a window.
- The offscreen frame is still rendered and discarded. A host without a render node cannot run
  this mode; a future null sink could remove the GPU requirement, but it would also remove
  dmabuf import.
- The protocol enum grows by one variant. Older clients that parse a headless summary cannot
  understand the new value, but no older client can create such an instance; no version bump
  is needed.
- `display.scale` is irrelevant in headless mode; the guest is always 1:1.

## Alternatives

- **External headless compositor (Weston headless or similar).** Rejected: a new runtime
  dependency, a second socket convention and no shared keymap or dmabuf code.
- **Patch Waydroid to run without a display.** Rejected: a large upstream conflict for a mode
  that still needs a renderer for dmabufs.
- **A hidden winit window.** Rejected: it still needs a display server, which defeats the
  point of headless.
- **Keep the shell crate at its old budget and split the input code out first.** Deferred:
  splitting is a larger refactor than the feature and would move the same lines.
