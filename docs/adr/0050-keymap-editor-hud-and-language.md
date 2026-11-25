# 0050 – Keymap editor and HUD in the shell; shared UI language; panel budget

- **Status:** accepted
- **Date:** 2026-11-25
- **Decisions:** ADR-0005 (egui in-shell surfaces), ADR-0017 (keymap profile format),
  ADR-0022 (LOC budgets), ADR-0028 (per-app profiles), ADR-0049 (re-baselined budgets)
- **Gate:** the editor needs a second writer of profile files, or `bdroid-panel` grows past
  3600 production lines

## Context

The profile format (ADR-0017) made every controller type editable in JSON, but the shell had
only a placeholder keymap button: users had to leave the game and edit JSON by hand. The
sidebar strip already owns the same window, input path and per-instance lifetime, so a second
GUI stack would duplicate the work and could not draw markers exactly on the guest.

The launcher and the shell also had separate language settings: the launcher used
`localStorage`, the shell had no setting. `config.toml` is already the shared user file, and
`Language::resolved()` in `bdroid-core` is the only resolver of `system`.

`bdroid-panel` was at 495 production lines and its 1000-line budget assumed the strip alone.
The editor, marker geometry, field widgets and EN/RU table take it to 3340 lines.

## Decision

Keep the editor and the HUD in `bdroid-panel` and `bdroid-shell`:

- the keymap button opens a modal editor in place of the 300 px sidebar, on the same side;
  the guest is rescaled into the remaining area exactly like the strip;
- the editor edits a draft, captures chords, drags markers and palette items, and manages
  `default` plus per-app profiles; save is atomic and closes, cancel confirms a dirty draft;
  unknown JSON fields survive because every struct keeps them in `extra`;
- during play an input-transparent HUD draws only mappings with a binding, at the profile's
  `overlay_opacity` (bdroid extension, default `0.5`, `0` hides);
- the shell pauses and releases the keymap while the editor is open, and cancels physical
  touches so no finger stays down in the guest.

The globals stay in `config.toml`: add `user.language` (`system|en|ru`). The launcher reads
and writes it through the typed config commands and refreshes on window focus; the shell
receives `--config`, polls the file with the keymap's 500 ms cadence, and updates open
windows. `system` is resolved once, by `bdroid-core`, never by the webview.

Raise the `bdroid-panel` LOC budget from 1000 to 3600 (93 % after this change). The 150 %
failure gate, the 500-line warning and ADR-0022 stay unchanged.

## Consequences

- Editing and playing share one profile file and one parser; a save is a plain JSON rewrite,
  no migration. The daemon's per-app selection keeps working while the editor is closed.
- The HUD redraws an egui texture over the guest every frame. It registers no widgets, so it
  cannot steal input; its area follows the viewport, including letterbox bars.
- The shell is now a reader of `config.toml`; only the launcher and the CLI write it. A
  malformed file leaves the shell on `system` and logs a warning instead of failing to start.
- `bdroid-panel` becomes the second-largest UI crate and has two files over 500 lines
  (`keymap/mod.rs`, `keymap/fields.rs`); further growth is a split, not another raise.
- The editor draws an egui `SidePanel` plus a transparent `CentralPanel` over the whole
  window, so pointer coordinates are host coordinates in both scale layout and editor layout.

## Alternatives

- **Edit profiles only in the launcher** — no in-game preview, no marker placement over the
  guest, and the launcher would need the guest viewport; rejected.
- **A separate `bdroid-keymap-ui` crate** — splits the same egui/theme dependency for 3k
  lines and adds a crate boundary the shell immediately depends on; the existing panel crate
  is the natural owner.
- **Store the language per keymap profile or per instance** — language is a user preference
  shared by every window; per-profile would change it when the game changes.
- **Pass `--language` to the shell** — a stale copy that cannot update open windows; the file
  poll has the same cost as the existing keymap reload.
