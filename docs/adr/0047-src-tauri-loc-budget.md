# 0047 – Raise the `src-tauri` LOC budget for the launcher bridge

- **Status:** accepted
- **Date:** 2026-11-22
- **Decisions:** D22 (proof rules), plan 08 §4 (budgets), ADR-0005 (UI stack), ADR-0022 (LOC metric)
- **Gate:** a launcher command that needs its own crate, or a generated command layer

## Context

`apps/desktop/src-tauri` started as two Tauri commands (`rpc`, `subscribe`) and a 49-line
bridge under a 300-line budget. It now also carries the commands the launcher needs where
the daemon has no RPC yet or where the webview cannot reach the host: bug reports, doctor,
window state, uploads and pulls, keymap profiles, and user config. The crate measures 451
production lines, 150.3 % of 300, so `cargo xtask loc` fails even though `cargo clippy`,
`cargo test` and the desktop typecheck are green.

The commands are thin adapters over `bdroid-client`, `bdroid-core` and the CLI. Splitting
them into a second crate would add a workspace, a dependency edge and a second place to
register Tauri commands without moving any domain logic. Shaving two lines to stay under
the 150 % gate would pass this change and fail the next one.

## Decision

Raise the `src-tauri` budget from **300 to 600** production lines. The production-only
metric, the 150 % failure threshold and the ADR requirement for further raises stay
unchanged. Keep the bridge in `apps/desktop/src-tauri`; do not add a crate for it.

## Consequences

- `src-tauri` measures 451 lines (75 % of 600) after this change, with room for the
  remaining launcher flows.
- `docs/architecture.md` records the bridge as up to 0.6k Rust lines instead of 0.3k.
- The bridge stays a separate Cargo workspace: the root `cargo clippy`/`cargo test` never
  see it, and CI runs its checks explicitly.
- The Tauri command list remains the one place that maps a webview call to a daemon or
  CLI operation.

## Alternatives

- **Split the bridge into a crate** — adds a workspace and a dependency edge, and the
  command registration still lives here.
- **Keep 300 and delete two lines** — passes one run at 149.7 %, leaves no headroom and
  hides the real size.
- **Move keymap/config commands into `bdroid-core`** — core has no Tauri or filesystem
  adapter, and the launcher would still need the command wrappers.
