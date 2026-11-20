# 0045 – Window state is visible

- **Status:** accepted, amended 2026-11-20 (reopening is possible, see ADR-0046)
- **Date:** 2026-11-20
- **Decisions:** ADR-0031 (supervision), ADR-0032 (headless), ADR-0033 (detach), ADR-0043 (events)
- **Gate:** the shell gains a control channel or a backend that can recreate the window

## Context

ADR-0033 made the close button detach the instance: the shell destroys the host window,
keeps the Wayland socket and renders offscreen, and `bdroid stop` is the only way to end
it. The daemon knows only that the shell process is alive. A launcher therefore cannot tell
an open window from a detached or headless instance, and it learns about the close only by
polling and comparing screenshots.

The shell already reports its exit to the daemon through the supervisor. The detach path
has the same information but no channel to send it.

## Decision

Add an optional `window` field (`WindowState`: `open`, `detached`, `headless`) to
`instance.list` and `instance.status`, and a `window.state` event on the existing
`events.subscribe` stream. The daemon sets `open`/`headless` when it starts a shell and
clears the field when the shell stops. The shell reports a close with a new one-shot method,
`ui.detached(name)`, before it continues rendering; `ui.detached` only moves a tracked
window to `detached` and fails with `E_PRECONDITION` when there is no window.

Reattaching is not part of this decision. At the time of writing, Smithay's winit backend
had no public constructor for a window created after startup, and winit allows one event
loop per process, so a running shell could not create a second window; a control channel
that only reports state would not change that. ADR-0046 later showed that one loop can own
a sequence of windows and added the reattach path. `session` keeps its ADR-0035 behavior
(restart the guest), and a launcher that does not implement reopen can show `detached` and
offer stop.

## Consequences

- `hello.features` lists `ui.detached`; the generated protocol page and TypeScript bindings
  include `WindowState` and the new field.
- The client gains `window_detached`; the CLI does not need a new command yet.
- A detached window is visible in `bdroid ls --json`/`info --json` and in a launcher.
- Existing clients ignore the new optional field and event kind.
- When the shell stops, the field disappears; clients refetch alongside the state event.

## Alternatives

- **Infer the state from screenshots or the process table** — the daemon would guess from
  unrelated signals; the shell already knows the answer.
- **Recreate the window in the shell** — blocked by the winit single-event-loop rule above;
  it needs a backend or process split, which is a separate decision.
- **Keep the window alive but minimized** — rejected in ADR-0033: Wayland cannot hide a
  toplevel and the compositor leaves a taskbar entry.
