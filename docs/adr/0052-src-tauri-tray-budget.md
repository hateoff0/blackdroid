# 0052 – Raise the `src-tauri` LOC budget for the launcher tray

- **Status:** accepted
- **Date:** 2026-12-03
- **Decisions:** ADR-0022 (LOC metric), ADR-0047 (previous raise), ADR-0051 (launcher tray)
- **Gate:** a launcher command that needs its own crate, or a generated command layer

## Context

ADR-0047 raised the launcher bridge from 300 to 600 production lines when it measured 451.
The tray work in ADR-0051 added the StatusNotifierItem backend, the left-click open, the
close-to-tray state and the Settings switch. `apps/desktop/src-tauri` now measures 1046
production lines, 174 % of 600, so `cargo xtask loc` fails even though clippy, the Rust tests
and the desktop typecheck are green.

The added code is still adapter code: it registers Tauri commands, owns launcher-local state
and maps a tray event to `show_main`/`exit`. Splitting it into a crate would add a workspace
and a dependency edge for one consumer, and would not move any domain logic.

## Decision

Raise the `src-tauri` budget from **600 to 1100** production lines. The production-only
metric, the 150 % failure threshold and the ADR requirement for further raises stay
unchanged. Keep the bridge in `apps/desktop/src-tauri`.

## Consequences

- `src-tauri` measures 1046 lines (95 % of 1100) after this change. The next launcher change
  needs a split or another budget ADR, not just a few lines.
- The tray remains a launcher concern: no daemon RPC, no `config.toml` key and no CLI
  registry entry were added for it.
- The bridge stays a separate Cargo workspace: the root `cargo clippy`/`cargo test` never
  see it, and CI runs its checks explicitly.

## Alternatives

- **Split the bridge into a crate** — adds a workspace and a dependency edge while the
  command registration still lives here.
- **Trim comments to stay under 900** — games the metric and hides the real adapter size.
- **Move the tray into `bdroid-core`** — core has no Tauri, tray or window adapter.
