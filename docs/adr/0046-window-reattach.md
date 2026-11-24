# 0046 – A detached window can be reopened

- **Status:** accepted, 2026-11-20
- **Date:** 2026-11-20
- **Decisions:** ADR-0025 (scoped Smithay fork), ADR-0033 (detach), ADR-0045 (window state)
- **Gate:** the patched Smithay rev is published and reachable from CI

## Context

ADR-0033 made closing the shell window detach the instance: the toplevel is destroyed, the
guest keeps its Wayland socket and Android session, and `bdroid stop` is the only exit.
ADR-0045 made the detached state visible, but a launcher could only offer Stop.

Winit allows one `EventLoop` per process, not one window: the spike created a window,
dropped it, and created a second window on the same loop. Smithay's backend hid that: it
built the loop and window in one constructor and kept the `Arc<Window>` inside
`WinitEventLoop`, so dropping the backend never destroyed the toplevel and there was no
public way to build a backend for a second window.

## Decision

Keep the winit event loop alive for the whole shell, including while detached.

Patch the pinned `hateoff0/smithay` fork (branch `v0.7-relative`, same scope as ADR-0025):

- `WinitEventLoop::create_window(attributes)` creates a window on the live loop, stores it,
  and filters window events by its `WindowId`;
- `WinitEventLoop::release_window()` drops the loop's reference without stopping the loop;
- `winit::init_from_window(window)` builds a `WinitGraphicsBackend` (EGL display, surface,
  GLES renderer) for an existing window.

`bdroid-shell` pumps the winit loop directly instead of registering it as a calloop source,
because reattaching needs `&mut WinitEventLoop`. The 60 Hz render loop already polls, so
no wakeup is lost. Closing the window swaps to the headless sink and releases the window;
reopening builds the backend and swaps back, then resets the host output, damage tracker
and viewport. The guest output, Wayland socket and session are untouched.

The daemon gets a control channel:

- the shell binds `$XDG_RUNTIME_DIR/bdroid-shells/<name>.ctl` (0600);
- `window.open` connects, writes `open\n`, and the shell answers `window open` or `error …`
  after it has tried to create the window; the daemon sets `WindowState::Open` only on
  success;
- the shell mirrors `open`/`detached`/`headless` to `<name>.window` so a daemon restart
  does not lose the state; `stop` removes both files.

`Start` stays `instance.up`. `Open` is `window.open`, never `session.start` (ADR-0035
restarts the guest). Headless and direct instances have no window and reject the call.
If the shell is old or does not answer, the launcher offers Stop + Start and states that
Android state is lost.

## Consequences

- Closing and reopening keeps the same guest PID, boot id and foreground app.
- `hello.features` lists `window.open`; the client gains `window_open`; the CLI is
  unchanged (the launcher and tests use the RPC).
- The control socket is another small protocol surface; it only accepts `open`, lives in
  the user's runtime directory, and is removed on stop.
- The fork grows a second scoped commit; publish it and update the pin before merging.
- `window.open` is idempotent for an open window and rejects every other state.
- The winit loop must not be registered with calloop: doing both would dispatch events
  twice.

## Alternatives

- **Hide the window** — Wayland has no unmap; rejected in ADR-0033.
- **Start a new shell process** — the guest already owns the old Wayland socket; the
  session would have to restart, losing Android state.
- **`session.start` on a running instance** — restarts the guest (ADR-0035).
- **Stop + Start** — works everywhere, but loses unsaved Android state; kept as the
  fallback, not the primary action.
