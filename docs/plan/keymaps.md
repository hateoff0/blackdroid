# Keymaps: keyboard and mouse as guest touches

Status: implemented in `bdroid-core`, `bdroid-shell` and `bdroid-cli`; S5 passed live on
2026-11-15 (a bound key opened Android's notification shade). Evidence is tracked in
[`../status.md`](../status.md). Decisions: ADR-0004 (shell), ADR-0006 (input path),
ADR-0017 (profile format).

## Goal

A user sitting at the host runs an Android game in the instance window and plays it with a
keyboard and mouse. The shell turns bound host inputs into `wl_touch` events for the guest;
the guest sees ordinary multi-touch, not a special input device. Nothing runs inside the
guest and no ADB input path is involved.

The controllers and the on-disk profile come from
[scrcpy-mask](https://github.com/AkiChASE/scrcpy-mask), not from a new schema. XtMapper is a
guest-side Android remapper; its profile is line-based and tied to an in-Android service, so
it is only a behavioural reference for direction pads.

## Profile location

- `~/.config/bdroid/keymaps/<instance>.json`, one file per instance.
- The daemon resolves the profile next to the user config and passes it as
  `bdroid-shell --keymap <path>` when the file exists. A missing file means "no keymap".
- The daemon parses the profile before spawning the shell, so a broken profile fails
  `session start` with a `Precondition` error instead of a dead window.
- `display.mode=direct` never starts the shell, so keymaps apply to `shell` mode only.

## Format

The file is scrcpy-mask's `MappingConfig` JSON, unchanged:

```json
{
  "version": "0.0.1",
  "original_size": { "width": 2560, "height": 1440 },
  "pin_order": null,
  "mappings": [
    {
      "type": "SingleTap",
      "id": "jump",
      "position": { "x": 2200, "y": 1200 },
      "pointer_id": 0,
      "duration": 50,
      "bind": ["Space"]
    }
  ]
}
```

- `version` is scrcpy-mask's free-form app version, not a schema number. The parser accepts
  any non-empty string; the shape is checked structurally.
- Positions are absolute pixels in `original_size` and are scaled to the fixed guest output.
- `bind` is an array of scrcpy-mask input names (`KeyW`, `ControlLeft`, `M-Left`, `ScrollUp`,
  `G-South`). Several elements are a chord: every input must be held. An empty array is a
  placeholder and never triggers. `KeyW+ShiftLeft` inside one element is accepted for
  hand-written files.
- Names map to Linux evdev codes in `bdroid-core`; the shell receives XKB keycodes (evdev +
  8) and subtracts the offset.
- Limits enforced at the door: 1 MiB, 512 mappings, `original_size` 1..=16384 per axis.

Supported `type`s in v1:

| Type | Behaviour |
|---|---|
| `SingleTap` | Down at `position`, Up after `duration` ms. The release does not shorten it (scrcpy-mask's non-`sync` behaviour). |
| `RepeatTap` | While held, a `duration`-long tap every `interval` ms; the first tap fires after one interval. Releasing lifts a tap that is still down. |
| `MultipleTap` | One sequence of down/up items; each item waits `wait`, holds `duration`. |
| `Swipe` | Down at the first point, linear interpolation through `positions` over `duration` per segment, then Up. |
| `DirectionPad` | Holds a touch at `position`; the initial swipe to the direction offset takes `initial_duration`; eight directions via two axes; opposite directions cancel back to the centre without lifting; Up only when all four keys are released. `up_boost_key` scales upward movement by `up_boost_scale`. |
| `Fire` | Holds a touch at `position` while the binding is held. |
| `Observation` | Holds a touch at `position` and moves it with the host pointer, scaled by `sensitivity_x/y`, clamped to `max_radius` when non-zero. |

Deferred and kept verbatim as `Unsupported` (the rest of the profile still works):
`Fps`, `MouseCastSpell`, `PadCastSpell`, `CancelCast`, `RawInput`, `Script`.
`DirectionBinding::JoyStick` parses but is reported because the shell has no gamepad input
path. Randomization, script hooks and `sync` are ignored by v1 and are not rewritten.

## Input path

1. Winit delivers a key or pointer button to the shell.
2. F11 is reserved: it toggles host fullscreen and never reaches the guest.
3. If the input is in any mapping's binding set, the shell updates the keymap engine and does
   not forward it to the guest keyboard/pointer. Chord members are captured too.
4. Otherwise the event follows the normal seat path.
5. The engine emits `Down`/`Motion`/`Up` commands in guest coordinates; the shell applies
   them to `wl_touch` with a serial and the frame timestamp.
6. Timed controllers are advanced once per frame by `Keymap::tick`; immediate edges are
   flushed at the end of the input event.

Focus loss calls `release_all`: pending timers are dropped, pressed state is cleared, and
every touch that is still down receives an `Up`. The guest cannot see a stuck finger.

Touch slots are the profile's `pointer_id` (clamped to `u32`). A slot is reference-counted
so a broken profile that reuses a `pointer_id` cannot send two consecutive `Down`s without an
intervening `Up`.

Scaling uses the fixed guest output, not the host window: `stretch`, `fit` and `native` all
inject into the same 1280×720 (or instance-configured) guest surface. `fit` letterbox bars
are host-only and cannot produce off-screen touches.

## CLI

| Command | Effect |
|---|---|
| `bdroid keymap path <name>` | Print `~/.config/bdroid/keymaps/<name>.json`. |
| `bdroid keymap show <name>` | Print the normalized profile as JSON. |
| `bdroid keymap validate <name>` | Parse the profile, print warnings for deferred/broken mappings; non-zero only on parse errors. |
| `bdroid keymap init <name> [--width N] [--height N] [--force]` | Write an empty profile atomically if none exists. |

`--json` is honoured by `path`, `validate` and `init`. Instance names are validated with
`InstanceName`, so a name cannot escape the keymap directory.

## Checks

- `crates/bdroid-core/src/keymap/binding.rs`: key names, chords, mouse/gamepad names, evdev
  codes.
- `crates/bdroid-core/src/keymap/profile.rs`: a realistic scrcpy-mask profile with all v1
  types plus deferred ones, round-trip, diagnostics, zero size, unknown key, size limit.
- `crates/bdroid-shell/src/shell/keymap/tests.rs`: tap duration, chords, swipe interpolation,
  direction-pad initial swipe/cancel/lift, repeat timing, multiple taps, observation clamp,
  focus loss, scaling, interception set.
- `crates/bdroidd/src/shell/tests.rs`: an existing profile reaches the shell; a broken one is
  rejected before the spawn.

## Open

- `Fps`/mouse-look needs relative pointer motion, which Smithay 0.7's winit backend drops.
  A custom winit loop or a Smithay patch is required; until then the type is deferred.
- Gamepad bindings (`G-*`) parse but the shell has no gamepad seat/device path.
- Randomization, script hooks and the HTTP/WebSocket API are scrcpy-mask features not ported.
- S5 used SystemUI's notification shade; a real game with visible touch feedback remains the
  recommended acceptance check for controller tuning.
