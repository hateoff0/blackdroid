# 0031 – Closing the instance window stops the instance

- **Status:** accepted, amended 2026-11-17 (window close detaches; see ADR-0033)
- **Date:** 2026-11-16
- **Decisions:** —
- **Gate:** headless instances or a background/detach mode become a product surface

## Context

`bdroid-shell` handles `WinitEvent::CloseRequested` by leaving its event loop and exiting with
code 0. The daemon spawned the shell but did not supervise the child: it noticed the exit only
on the next lifecycle operation, and that path removed the registry entry without touching the
container. The LXC container, Android, the per-instance ADB server and the Waydroid session
kept running while the guest lost its only display.

The result was a half-dead instance. `bdroid ls` could still report `Running`, `screencap`
often worked, and reopening was unreliable: `waydroid session start` refuses a second session
while the old one owns the D-Bus name. The documented recovery was `stop`, `start`, `session`.

## Decision

`bdroidd` supervises every shell child it spawns. When the child exits without an intentional
`stop_shell`, the daemon runs the normal stop path: rootd `container.stop`, per-instance ADB
stop, removal of the pid/socket/foreground files, and state `Stopped`. An intentional stop
removes the child from the daemon registry before killing it, so the monitor can tell the two
cases apart. A shell crash or SIGKILL is handled the same way.

The policy is fixed in this step. `detach`/background instances and headless mode are separate
product modes; when they land, the daemon will choose between stopping and leaving the instance
running, and the shell will stay unaware of containers and rootd.

Amended 2026-11-17: background close landed as ADR-0033. Closing the window no longer exits
the shell; it detaches the window and keeps rendering offscreen. This supervision path now
covers crashes, SIGKILL and other real exits, not the close button.

## Consequences

- An unrequested shell exit stops Android and releases the ADB port instead of leaving an
  invisible guest behind; `instance.list` reflects the stop.
- The daemon reacts within one 250 ms poll interval; there is no auto-restart.
- A failed stop is not cached as `Stopped`: the daemon logs the error, clears the cached state
  and the next list asks rootd for the real one.
- The daemon can only supervise children spawned by the current process. After a daemon restart
  the pid file still lets an explicit stop kill the shell, but a spontaneous exit is not
  observed until the next lifecycle command.
- A stop that races a spontaneous exit may issue `container.stop` twice; the rootd stop path is
  already idempotent and tolerates a stopped container.
- ADR-0033 reuses this supervision path for real exits. Reopening a detached window is still
  future work.

## Alternatives

- **The shell sends an explicit "close" RPC before exiting.** Rejected: it does not cover
  crashes, SIGKILL or OOM, and it would give the compositor a lifecycle connection it does not
  need.
- **Keep the current behavior.** Rejected: it leaves a running guest without a display and a
  state that does not match reality.
- **Make stop/detach configurable now.** Deferred: `detach` is not usable until reopening a
  window is reliable, and a setting whose non-default value is broken is worse than no setting.
