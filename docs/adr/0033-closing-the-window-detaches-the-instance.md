# 0033 – Closing the window detaches the instance

- **Status:** accepted
- **Date:** 2026-11-17
- **Decisions:** ADR-0004 (shell), ADR-0031 (supervision), ADR-0032 (offscreen sink)
- **Gate:** a live instance survives a window close and answers ADB until `bdroid stop`

## Context

ADR-0031 made a shell exit stop the instance. That fixed the half-dead state after a crash,
but it also made the close button a stop button: a user who closes the window to get it out
of the way loses Android, the session and the ADB port. Headless mode (ADR-0032) covers
instances that never had a window, not an instance whose window was closed.

Keeping the container alive without a display is not an option: the guest loses its only
output, hwcomposer destroys the toplevel and the instance is effectively broken. The display
service has to stay, and the compositor already has an offscreen path.

## Decision

`WinitEvent::CloseRequested` no longer exits the shell. It detaches the window:

- The shell keeps running with the same Wayland display, socket, seat, dmabuf global and
  guest output.
- Before hiding, the shell creates a persistent `Xrgb8888` `GlesTexture` at the current window
  size with its existing renderer. Every frame then goes through the same
  `OutputDamageTracker` into that texture and is dropped; nothing is submitted. This is the
  headless sink from ADR-0032, attached to the window renderer so dmabuf imports and buffer
  release keep working.
- The host output switches to `Transform::Normal` and the damage tracker is recreated, so the
  offscreen target is not rendered upside down. Resize events are ignored while detached.
- The window is hidden with `set_visible(false)` and minimized with `set_minimized(true)`.
  Wayland ignores `set_visible`, X11 uses both. A compositor that ignores minimize leaves the
  window visible; the instance still works.
- The shell releases synthesized touches and the pointer lock, marks itself unfocused and
  ignores host input while detached.
- If the offscreen target cannot be created, the shell logs the error and keeps the window
  visible. The instance keeps running.
- A shell crash, SIGKILL or an intentional `stop_shell` still stops the instance (ADR-0031).
  The daemon supervision path is unchanged; it now observes only real exits.

Reopening a detached window is not part of this step. A detached instance is stopped with
`bdroid stop`; the next `bdroid session` creates a fresh window.

## Proof

- Host smoke test: a window shell in a nested virtual Wayland session was closed through the
  compositor's scripting API. The process stayed alive, logged
  `window closed; the instance keeps running in the background`, and reported no render
  errors afterwards. No guest or ADB was involved.
- The offscreen EGL path is already smoke-tested by ADR-0032 on this host.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo xtask ci` are clean.

The live gate is open: closing a real instance window must leave the instance reachable over
ADB until `bdroid stop`.

## Consequences

- Closing the window is no longer a stop. The user must use `bdroid stop` (or the launcher's
  Stop action) to release the ADB port and the container.
- A detached shell keeps rendering every frame and dropping it, so it still uses the GPU and
  the guest keeps its frame loop. That is the cost of keeping the display service alive.
- The window cannot be reopened in this step; `set_minimized` is one-way on Wayland. A later
  reattach needs a new window or a compositor-specific restore path.
- The host output and viewport stay at the size they had when the window was closed.
- The detach path adds about 100 production lines; `bdroid-shell` is 6046/5500 (109 %) after
  it, below the 150 % CI failure threshold.
- ADR-0031's close-stops behavior is narrowed to crashes and signals; the stop path itself is
  unchanged.

## Alternatives

- **Keep close = stop.** Rejected: the user asked for background instances, and a close
  button that kills Android is surprising.
- **Hide the window and stop rendering.** Rejected: the guest would stop receiving frame
  callbacks and its buffer flow would stall; smithay releases replaced buffers only on commit.
- **Create a second surfaceless renderer for the detached state.** Rejected: dmabuf imports
  and the dmabuf global belong to the window renderer; a second EGL context would not share
  them.
- **Leave the container running without a display.** Rejected: hwcomposer destroys the
  toplevel and the guest loses its output.
