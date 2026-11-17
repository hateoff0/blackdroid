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

Wayland has no unmap: `xdg_toplevel` only disappears when the client destroys it. A first
draft kept the window backend and called `set_visible(false)` plus `set_minimized(true)`.
Wayland ignores visibility, and the compositor honors the minimize request but keeps a taskbar entry;
the user rejected a window that only minimizes. Destroying the toplevel is the only portable
way to make the window disappear.

## Decision

`WinitEvent::CloseRequested` no longer exits the shell. It detaches the window:

- The shell keeps running with the same Wayland display, socket, seat, dmabuf global and
  guest output.
- The close request only sets a flag; the run loop applies it after `dispatch` returns,
  because a calloop source cannot remove itself from its own callback.
- The shell first creates the offscreen sink from ADR-0032 at the current window size: a
  surfaceless EGL display, a context and a persistent `Xrgb8888` `GlesTexture`. If that
  fails, the window stays open and fully functional.
- On success the window backend is dropped and its winit event loop is removed from the
  calloop loop. Dropping the event loop closes the host Wayland connection, which destroys
  the toplevel and its surface; the window leaves the compositor's window list and taskbar.
  The guest display is unaffected: it lives on the shell's own Wayland display.
- A new surfaceless context is safe because render elements import their buffer with the
  current renderer on every frame (`WaylandSurfaceRenderElement::from_surface`), so the next
  frame re-imports the guest's dmabufs into the new context. Shm formats are the same, and
  both EGL displays target the default device, exactly like headless mode.
- Every frame then goes through the same `OutputDamageTracker` into the texture and is
  dropped; nothing is presented. Buffer release keeps working.
- The host output switches to `Transform::Normal` and the damage tracker is recreated, so the
  offscreen target is not rendered upside down.
- The shell releases synthesized touches and the pointer lock, marks itself unfocused and
  ignores host input while detached: the winit source is gone, so no host events arrive.
- A shell crash, SIGKILL or an intentional `stop_shell` still stops the instance (ADR-0031).
  The daemon supervision path is unchanged; it now observes only real exits.

Reopening a detached window is not part of this step. A detached instance is stopped with
`bdroid stop`; the next `bdroid session` creates a fresh window.

## Proof

- Live on 2026-11-17: a real `shell1` window was closed through the compositor's scripting API
  (`closeWindow`, the same `xdg_toplevel.close` as the titlebar button). the compositor's window list
  went from one `blackdroid (shell1)` entry to zero; the shell process stayed alive and
  `bdroid ls` reported `running`; the Wayland socket stayed; ADB connected and `screencap`
  returned a 1280×720 PNG. The log had
  `window closed; the instance keeps running in the background` and no render errors after
  the close. `bdroid stop shell1` then removed the shell, the socket and the container and
  recorded `stopped`.
- The earlier minimize draft was checked live with `WAYLAND_DEBUG=1`: the client sent
  `xdg_toplevel.set_minimized`, the compositor applied it only after a surface commit, and the window
  stayed in the taskbar. That is the behavior this ADR replaces.
- The offscreen EGL path is smoke-tested by ADR-0032 on this host.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo xtask ci` are clean.

## Consequences

- Closing the window is no longer a stop. The user must use `bdroid stop` (or the launcher's
  Stop action) to release the ADB port and the container.
- A detached shell keeps rendering every frame and dropping it, so it still uses the GPU and
  the guest keeps its frame loop. That is the cost of keeping the display service alive.
- The window cannot be reopened in this step; it is destroyed. A later reattach needs a new
  window and a new backend, not a compositor-specific restore.
- The host output and viewport stay at the size they had when the window was closed.
- The detach path reuses the headless sink and adds no second renderer implementation.
- ADR-0031's close-stops behavior is narrowed to crashes and signals; the stop path itself is
  unchanged.

## Alternatives

- **Keep close = stop.** Rejected: the user asked for background instances, and a close
  button that kills Android is surprising.
- **Hide the window and stop rendering.** Rejected: the guest would stop receiving frame
  callbacks and its buffer flow would stall; smithay releases replaced buffers only on commit.
- **Minimize the window and keep it in the taskbar.** Rejected live: the user wants the
  window gone, not minimized. Wayland has no unmap, so the toplevel has to be destroyed.
- **the compositor `skipTaskbar` window rules.** Rejected: compositor-specific, not portable.
- **Leave the container running without a display.** Rejected: hwcomposer destroys the
  toplevel and the guest loses its output.
