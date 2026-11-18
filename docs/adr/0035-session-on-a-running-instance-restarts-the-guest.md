# 0035 – `session` on a running instance restarts the guest

- **Status:** accepted
- **Date:** 2026-11-18
- **Decisions:** D6 (input path), ADR-0031, ADR-0033
- **Gate:** a winit or Smithay reattach path that creates a second window in the same shell
  process

## Context

`bdroid session` starts the desktop-user Waydroid session. The daemon also starts the
container supervisor and the shell, because a session without a display or network is
useless. On an instance that is already running, `start_session` used to call `start_shell`
unconditionally; `start_shell` stops the old compositor and binds a new Wayland socket.
The running Waydroid session stays connected to the old socket, so the new window has no
guest surface and shows black, while the command reports success.

Reattaching the guest to a new window in the same shell process would avoid the reboot:
the shell would create a second winit window after the first was dropped, keep the same
Wayland socket and let the guest continue. The spike on the pinned versions (winit 0.30.13,
Smithay 0.7.0 fork) found that winit's `EVENT_LOOP_CREATED` flag is reset only on the web
backend; a desktop process can create exactly one `EventLoop`. Smithay's winit backend also
creates the event loop and the window together (`init_from_attributes_with_gl_attr`), and
`WinitEventLoop` does not expose the inner event loop for a second `create_window`. A
reattach would need a Smithay fork change and a winit change, which is larger than this
fix and reopens the pinned-fork policy (ADR-0025).

## Decision

When `start_session` finds the container `Running`, `Starting` or `Frozen`, it stops it
first through the same path as `container.stop`: the container supervisor, the shell, the
ADB server and the foreground monitor are stopped, the state is recorded as stopped, and
the normal start sequence runs. This is the programmatic equivalent of `bdroid stop`
followed by `bdroid session`.

## Consequences

- `bdroid session` on a running instance reboots Android. The window shows the guest again,
  but open apps and unsaved state are lost; the command is not idempotent.
- The restart also stops the per-instance ADB server. As with the manual `stop` + `session`
  sequence, the user runs `bdroid adb start <name>` (and `bdroid adb connect <name>`) before
  ADB-backed features such as per-app profiles work again.
- A daemon restart does not change the decision: the container state is read from rootd,
  not from the in-memory cache.
- The proper reattach remains open. The gate is a winit or Smithay change that lets one
  shell process create a new window after the previous one is destroyed; until then this
  restart is the supported way to get the window back.

## Alternatives

- **Return an error on a running instance** — prevents the black window but leaves a
  detached shell with no way to reopen its window; the user still has to restart the guest.
- **Do nothing when the instance is running** — keeps the guest alive but the user who ran
  `session` to get the window back still has no window.
- **Keep the old shell and bind the new guest session to its socket** — the guest is already
  attached to that socket; a second Waydroid session does not reattach it, and the window
  remains gone.
- **Patch Smithay to split event-loop and window creation** — the correct long-term fix,
  deferred until the fork policy and the upstream API are ready; the spike above records
  why the pinned versions cannot do it.
