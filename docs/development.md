# Development

## Toolchain

- `rustup` with `rust-toolchain.toml` (pinned; MSRV = stable − 2).
- `cargo install cargo-deny` — `cargo xtask ci` runs license/advisory checks with it.
- `bun` — for `apps/desktop` when it lands (P2).

## Commands

| Command | What it does |
|---|---|
| `cargo xtask ci` | fmt --check · clippy `-D warnings` · tests · cargo-deny · gen-ts --check · loc · deps · (bun typecheck/test when `apps/desktop` exists) |
| `cargo xtask loc` | LOC table vs per-crate budgets (`xtask/src/crates.rs`); >150 % fails, files >500 lines warn |
| `cargo xtask deps` | transitive dep counts vs budgets, via `cargo tree` |
| `cargo xtask gen-ts` | TS bindings from `bdroid-proto` (ts-rs) → `apps/desktop/src/shared/proto/`; `--check` = CI mode |
| `cargo xtask commit-lint --commit-msg <path>` \| `--range a..b` \| `--title <text>` | Conventional Commits linter (closed type/scope lists) |
| `cargo xtask hooks install` | sets `core.hooksPath=.githooks` (`commit-msg` lint + personal-data `pre-push`) |

Run `cargo xtask ci` before every push; it is the same gate as GitHub Actions
(`.github/workflows/ci.yml`, `commit-lint.yml`).

## Layout

```
Cargo.toml            workspace: lints (unsafe_code=forbid, clippy deny), single version
rust-toolchain.toml   pinned stable toolchain
xtask/                dev tasks (std-only, zero dependencies)
crates/               bdroid-proto → bdroid-core → clients/daemons (P1, see architecture.md)
apps/desktop/         Tauri 2 + Vue 3 launcher (P2)
data/                 catalogs as TOML (channels, pins, compat) — P1
docs/adr/             decision records; docs/architecture.md is the contract
```

## Conventions that bite

- Crate roots carry `#![cfg_attr(not(test), deny(clippy::unwrap_used, ...))]`;
  `unsafe_code` is forbidden workspace-wide (`[workspace.lints]`).
- `bdroid-proto` is written by exactly one lane; protocol changes need an ADR.
- Substitution for tests happens at process boundaries (fake binaries in `PATH`,
  `BDROID_HOME` in a temp dir) — never traits-for-mocks.
- Budgets (LOC/deps) are machine-checked; raising one requires an ADR.
- Commits: Conventional Commits with the closed scope list (`cargo xtask help` → lint source
  `xtask/src/commit_lint.rs`).
