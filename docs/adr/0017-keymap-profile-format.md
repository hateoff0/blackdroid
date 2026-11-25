# 0017 – Keymap profile format: scrcpy-mask JSON, unchanged

- **Status:** accepted
- **Date:** 2026-11-15
- **Decisions:** D21
- **Gate:** a scrcpy-mask schema change that cannot be parsed or ignored

## Context

Two mature projects solve keyboard-to-touch mapping:

- **scrcpy-mask** (Apache-2.0) is a host-side client. Its profile is JSON:
  `version`, `original_size`, `mappings[]` tagged by `type`, with absolute positions,
  pointer ids, durations and binding arrays (`["KeyW"]`, `["ControlLeft","KeyW"]`,
  `["M-Left"]`).
- **XtMapper** (GPL-3.0) is a guest-side Android remapper. Its profile is a line-based
  Android data string tied to dpads, shift keys, mouse aim/walk and per-package profiles.

blackdroid's keymap is host-side, like scrcpy-mask, but the profile should be reusable
without asking users to rebuild their layouts. The project rule says files are the database
with a `schema_version` and migrations; a foreign format cannot carry our field without
breaking compatibility.

## Decision

Adopt scrcpy-mask's `MappingConfig` JSON verbatim as the per-instance profile. Store it at
`~/.config/bdroid/keymaps/<instance>.json`; the daemon passes it to the shell. Parse it in
`bdroid-core::keymap` with a 1 MiB size limit, 512 mappings and 16 384 px per axis.

Treat its `version` field as the format version (scrcpy-mask's free-form app version), not as
our integer `schema_version`; this is the documented exception to the files-as-database rule,
and ADR-0006 records why the format is shared. Unknown mapping types are preserved verbatim
and reported as deferred. A malformed supported mapping, an unknown key name or a zero-sized
`original_size` is a hard error before the guest starts.

v1 ports `SingleTap`, `RepeatTap`, `MultipleTap`, `Swipe`, `DirectionPad`, `Fire`,
`Observation` and `Fps` (the latter through the scoped Smithay fork, ADR-0025).
`MouseCastSpell`, `PadCastSpell`, `CancelCast`, `RawInput` and `Script` remain in the file; at
the time of this decision the engine ignored them. FPS open/close interaction taps are
implemented, and FPS dual touch is an opt-in profile mode. `Fps` carries optional bdroid extensions `recenter` (default
`true`), `pointer` (default `"touch"`), `acceleration` (default `0`) and `knee` (default
`1200`); a scrcpy-mask reader ignores the unknown fields. `SingleTap.sync` is honored.
`Fire.preserve_fps_control` (default `true`) and `Fire.follow_fps_motion` (default `false`)
control how a fire touch coexists with the FPS look touch. `mouse_as_touch` (default
`false`) is a top-level bdroid extension that turns the host mouse into one absolute touch
(ADR-0029). `DirectionBinding::JoyStick` reads gamepad axes through the shell's evdev source
(ADR-0027); `G-*` buttons use the same source. Randomization and script hooks are ignored and
preserved on rewrite.

Amended 2026-11-16: `MouseCastSpell`, `PadCastSpell` and `CancelCast` are implemented
(ADR-0030). `RawInput` and `Script` remain deferred and are still preserved verbatim.

Amended 2026-11-25: `overlay_opacity` (`0.0..=1.0`, default `0.5`) is the HUD opacity,
stored per profile. Every mapping struct, `KeymapProfile`, `DirectionBinding` and
`FpsInteraction` keeps unknown JSON in a flattened `extra` map and writes it back, so a
launcher or a newer scrcpy-mask field survives an editor save. The in-shell editor
(ADR-0050) edits all implemented types and keeps `Unsupported` entries visible, read-only
and deletable.

## Consequences

- An existing scrcpy-mask profile can be copied into the keymap directory and used as-is.
- The parser must keep tolerating scrcpy-mask fields it does not use; adding required fields
  in future versions would break imports.
- Our own schema evolution is structural, not numeric. Removing or renaming a supported
  field needs a new ADR, not a silent migration.
- Ported controller semantics are Apache-2.0; `THIRD_PARTY.md` records the upstream commit,
  files and modifications. XtMapper contributes behaviour (8-direction dpad, opposite
  cancellation) only; no Kotlin code is copied.
- XtMapper's per-package auto-switching is not part of the profile. The format stays
  package-agnostic; selection by foreground package is the file layout in ADR-0028, owned by
  the daemon and the shell.

## Alternatives

- **New TOML schema with `schema_version`** — rejected: no scrcpy-mask import, every existing
  layout is rewritten by hand, and the controller vocabulary would diverge.
- **XtMapper line format** — rejected: guest-side concepts, no absolute multi-touch positions,
  and its dpad/shift-key model cannot express swipes and taps cleanly.
- **JSON with our own `schema_version` alongside `version`** — rejected: two version fields
  and a compatibility promise we cannot enforce; the structural parser is the check.
