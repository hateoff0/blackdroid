# 0029 – Mouse as one absolute touch

- **Status:** accepted
- **Date:** 2026-11-16
- **Decisions:** D6 (input path), ADR-0006, ADR-0017, ADR-0028
- **Gate:** passed live on 2026-11-18: in `dev.bdroid.pointertest`, a mouse click and drag
  acted as one absolute finger, no pointer events reached the app, and Escape and focus
  loss lifted the finger

## Context

The shell forwards host pointer events to the guest as a pointer. Android apps that only
implement touch controls ignore that pointer, so the mouse cannot press an on-screen button
or drag a list. Keymaps can bind keys and buttons to fixed touches, and `Fps` turns relative
motion into a look touch, but there is no way to use the mouse as a general finger.

XtMapper's mouse walk maps the cursor to a touch inside a fixed radius around an anchor. That
model suits a virtual joystick, not arbitrary UI. The needed behaviour is simpler: the cursor
is the finger, the left button is down/up, and the guest never sees the pointer.

## Decision

Add a profile-level extension:

```json
"mouse_as_touch": true
```

The field is absent from existing scrcpy-mask profiles and defaults to `false`; it is
preserved on `keymap show` and a rewrite. scrcpy-mask ignores unknown top-level fields.

- The engine reserves the first free touch slot in `0..=9` that no mapping uses. If every
  standard slot is taken, the mode is disabled and a diagnostic reports it; the shell then
  forwards pointer events normally.
- Pointer motion updates the touch position but emits nothing until the left button is down.
  While down, motion emits one `Motion` per host event. The button press emits `Down` at the
  last host position, release emits `Up`.
- All pointer buttons and axis events are swallowed while the mode is active: the guest must
  not receive a pointer alongside the touch. Other buttons do not map to touches.
- Motion outside the guest rectangle (letterbox bars) is ignored; the touch keeps its last
  position.
- Escape lifts an active drag. When no drag is active, Escape is not swallowed and reaches
  the keyboard path. Focus loss, a profile reload and an unload lift the touch through
  `release_all`.
- FPS look wins while it is active: relative motion and the FPS pointer-lock path run first.
  When FPS is not active, mouse-as-touch handles the mouse even if a mapping binds `M-Left`.
- The host cursor stays visible as the touch indicator. The mode does not hide or lock it.

## Proof

- `bdroid-core` tests parse and round-trip the field, keep it out of an empty profile, pick
  the first free slot around existing mappings, and report the all-slots-taken diagnostic.
- `bdroid-shell` tests the engine: motion before a press emits nothing, press emits `Down` at
  the last position, drag emits `Motion`, release emits `Up`, a second release is a no-op,
  the reserved slot avoids a mapping's slot, and `release_all` lifts and resets the touch.
- The shell wiring is small: motion, button and axis handlers check the mode, and the
  existing focus-loss/reload path already calls `release_all`.
- The live gate passed on 2026-11-18: `dev.bdroid.pointertest` received one absolute
  finger (`id 0`), `events: 0`, and every gesture ended in `UP`; Escape and focus loss
  lifted a held drag without a following touch event.

## Consequences

- A profile can now use the mouse as a finger without any key binding, including a profile
  with `mappings: []`. `bdroid keymap init` still writes a profile without the field.
- Right click, middle click and scroll do nothing in this mode. A future mapping can bind
  them if a use appears; today the rule is "no pointer events reach the guest".
- A drag that leaves the guest rectangle stops moving but stays down. Releasing outside the
  window may not deliver a release; focus loss or Escape lifts it. Winit does not deliver
  absolute motion outside the window without a grab.
- The mode uses one of the ten standard touch slots. Profiles with ten simultaneous pointer
  ids cannot use it; the diagnostic says why.
- `mouse_as_touch` and an FPS mapping can coexist: FPS look owns the mouse while toggled,
  and mouse-as-touch owns it otherwise. This is useful for a game with a look mode and
  touch UI, but the profile author must not expect both at once.
- The touch follows the host cursor, so host pointer acceleration applies. This is intended:
  the cursor is visible and the user aims it. It is not a raw relative look path.

## Alternatives

- **A new mapping type (`"type": "MouseTouch"`)** — would be ignored or rejected by
  scrcpy-mask's polymorphic mapping parser and adds a position/bind shape the mode does not
  need. A top-level flag is a smaller extension.
- **Always keep a touch down and move it** — Android would see a permanent finger, breaking
  scrolling, hover and any UI that expects a lift. Down/up on the left button is explicit.
- **XtMapper's radius model** — designed for a virtual joystick around a fixed anchor, not
  for pressing arbitrary UI. A direction-pad mapping already covers that use.
- **Forward pointer events as well as touches** — Android would show its pointer and the
  touch, and games would react to both. The mode exists to prevent that.
- **Use the native relative pointer FIFO** — that path moves Android's pointer, which
  touch-only apps ignore; it is the opposite of this feature (ADR-0026).
