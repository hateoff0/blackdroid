# 0048 – Instance state follows the container, not the Android boot

- **Status:** accepted, 2026-11-23
- **Date:** 2026-11-23
- **Decisions:** ADR-0031 (shell supervision), ADR-0043 (pushed state)
- **Gate:** a client needs a boot phase that `boot_completed` cannot express

## Context

`InstanceState` described both the LXC container and the guest boot: rootd reported
`Starting` until `getprop sys.boot_completed` returned 1 and only then reported `Running`.
That matched the shell case, where the host window appears with the first frames, but not
direct mode, where Waydroid's own window is visible as soon as SurfaceFlinger starts and a
first boot can keep the flag false for minutes. The launcher rendered every non-`running`
state as a start spinner, so a live guest looked stuck. `InstanceStatus` already carries
`boot_completed` separately, so the state field was duplicating it.

## Decision

`container.status` reports `Running` as soon as LXC reports `RUNNING`; `boot_completed`
reports the Android boot phase on its own. `bdroidd` publishes `Running` when it observes
that container state and continues to wait for `sys.boot_completed=1` before connecting
ADB, so `bdroid up` and `instance.up` keep their "ready" meaning. The launcher drives its
action buttons from the live state instead of a blocking call.

## Consequences

- A direct-mode window reads `Running` while Android boots; `bdroid ls` can show `running`
  with `boot_completed=no`.
- `bdroid up` still waits for boot before returning, but the state event arrives earlier.
- Any client that used `Running` as "boot finished" must read `boot_completed`.
- No protocol or storage change; existing status consumers keep working.

## Alternatives

- Keep `Starting` until boot: rejected, because a visible, usable guest window is not
  starting.
- Add a separate `Booting` state: rejected, `boot_completed` already expresses it without a
  proto break.
- Have the launcher poll `instance.status`: rejected, every other client would still see
  the false state.
