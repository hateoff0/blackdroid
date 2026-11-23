# 0030 – Cast spells with the mouse and a pad

- **Status:** accepted
- **Date:** 2026-11-16
- **Decisions:** D6 (input path), ADR-0006, ADR-0017, ADR-0026, ADR-0029
- **Gate:** passed live on 2026-11-23: a real game's directional ability followed the mouse
  or a stick, and cancel interrupted it

## Context

scrcpy-mask has three mapping types for aimed abilities: `MouseCastSpell` (hold a key, aim
with the mouse, release to fire), `PadCastSpell` (hold a key, aim with a direction pad or
stick) and `CancelCast` (a short swipe that cancels the active ability). They share one
active-cast slot, a release mode and an opening swipe. Without them a profile that imports
from scrcpy-mask loses the ability controls, even though every other mapping works.

The existing engine already has the pieces: touch slots, relative mouse motion, gamepad
axes, direction-pad blocking and timed touch commands. The missing part is the cast state
machine and its pointer-capture rule.

## Decision

Implement the three types with scrcpy-mask's field names and semantics.

- **One active cast.** Starting a cast releases the previous one first. `MouseCastSpell` and
  `PadCastSpell` use one touch slot each; `CancelCast` owns none.
- **Mouse aim.** The touch opens at `position`. The cursor offset from `center` is scaled by
  `horizontal_scale_factor`/`vertical_scale_factor`, clamped inside `cast_radius`, then
  mapped to a swipe of up to `drag_radius`. `initial_duration` is the opening linear swipe;
  after it the touch follows further relative motion. `cast_no_direction` keeps the touch at
  `position`.
- **Mouse capture.** The pointer is locked while a mouse cast is active unless FPS look owns
  it, `cast_no_direction` is set, or the release mode is `OnPress`. Capture starts with the
  key press and ends on release, cancel, Escape or focus loss. `OnPress` releases after the
  opening swipe and never captures.
- **Release modes.** Mouse: `OnPress`, `OnRelease`, `OnSecondPress`. Pad: `OnRelease`,
  `OnSecondPress`. A second press of the same binding releases an `OnSecondPress` cast; the
  first key-up does nothing. Releasing an `OnRelease` cast lifts it immediately. `CancelCast`
  is ignored for `OnPress` casts, matching scrcpy-mask's active-slot rule.
- **Pad aim.** `PadCastSpell` opens the touch at `position` and moves it by `drag_radius`
  from `pad_bind` (four buttons or two `JoyStick` axes, normalized to length <= 1). The
  source Y axis is negated for screen coordinates. `block_direction_pad` lifts active
  direction pads at cast start and blocks them until the cast ends; a dirty flag restarts
  them from still-held buttons without a new input edge.
- **Cancel animation.** `CancelCast` waits for the opening swipe, moves linearly to its
  `position` in 50 ms, applies ten `+5 px` x-nudges over the next 50 ms, then lifts. The
  pointer is released as soon as the cancel starts.
- **Lifecycle.** Escape aborts the active cast immediately, in addition to leaving FPS look
  and lifting mouse-as-touch. Focus loss, a profile reload and an unload lift it through
  `release_all`. Cast touch slots are reserved from mouse-as-touch.
- **Compatibility.** Randomization fields and `script_hooks` are parsed and preserved on a
  rewrite, but not executed. Unknown fields are ignored by serde as before.

## Proof

- `bdroid-core`: parse and round-trip for all three types, preservation of `script_hooks`,
  gamepad detection, broken-radius/axis/empty-binding diagnostics, and mouse-as-touch slot
  avoidance. Core tests: 45.
- `bdroid-shell`: mouse press/aim/radius clamp, initial swipe, `OnPress`, `OnRelease`,
  `OnSecondPress`, `cast_no_direction`, cancel timing and nudge, pad axes, pad blocking and
  restart, replacement of an active cast, Escape/abort and `release_all`. Shell tests: 70.
- `cargo clippy -p bdroid-core -p bdroid-shell --all-targets -- -D warnings` is clean.
- The app-level live check passed on 2026-11-18: a `MouseCastSpell` touch visibly followed
  the cursor and clamped at `drag_radius`, `OnRelease` and `OnSecondPress` lifted on the
  expected edge, and `CancelCast` visibly swiped to its position and lifted.
- The real-game gate passed live on 2026-11-23 in a user check: a directional ability's aim
  followed the mouse/stick and cancel interrupted it.

## Consequences

- A profile can now import scrcpy-mask cast controls directly. The touch stays the default
  path; a cast is just another set of `wl_touch` events.
- Pointer capture now has two owners, FPS look and a cast. They are not mutually exclusive:
  if both are active, relative motion feeds both, which matches the upstream model. A cast
  that does not capture (`OnPress`, `cast_no_direction`) leaves the cursor visible.
- A blocking pad cast temporarily takes direction input away from direction pads. The dirty
  flag makes the restart deterministic instead of waiting for the user to release and press
  a direction again.
- Cancel is a fixed 100 ms animation. A game that expects a different cancel gesture needs a
  profile change, not a tuning field; the upstream shape has no duration field.
- Randomization, jitter and script hooks remain out. They make input non-deterministic or
  execute arbitrary profile logic; v1 does not ship either.
- Only one cast exists at a time. Starting another cast lifts the old touch first; there is
  no per-mapping concurrent cast state.

## Alternatives

- **Port randomization and script hooks** — rejected: non-deterministic input and a script
  runtime are a separate product decision, not part of the mapping vocabulary.
- **Separate cast state per mapping** — rejected: scrcpy-mask keeps one active cast, and
  multiple simultaneous aimed touches would need a new conflict policy.
- **Use the native relative pointer** — rejected: aimed abilities are touch controls in
  Android games; the pointer FIFO is for apps that request pointer capture (ADR-0026).
- **XtMapper-style guest injection** — rejected: it runs inside Android and is outside the
  host/guest boundary (ADR-0006).
- **Treat `CancelCast` as an immediate lift** — rejected: the nudge is what wakes games that
  only cancel on motion; an immediate Up can leave the ability armed.
