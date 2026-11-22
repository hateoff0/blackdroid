# AGENTS.md

Rules for humans and AI agents working on this repository. Read before writing code.

## Where the truth is

- [`docs/status.md`](docs/status.md) — implemented vs planned, live vs fake-fixture claims.
- [`docs/roadmap.md`](docs/roadmap.md) — ordered phases C2–G and acceptance.
- [`docs/architecture.md`](docs/architecture.md) — target contract; changes need an ADR.

## What this project is

A Waydroid superset for Linux: multi-instance Android with runtime bundles, image catalog,
ARM translators, ADB, a Smithay-based window shell, and a Tauri 2 + Vue 3 launcher.
Architecture: `docs/architecture.md`. Decisions: `docs/adr/` (D-numbers reference them).

## The ladder (apply in order, stop at the first step that works)

1. Does it need to exist at all? Remove features, options and flexibility nobody asked for.
2. Is it already in this codebase? Use the existing helper/pattern; do not start a second convention.
3. Standard library or platform feature? Use it.
4. An installed dependency? Use it — never add a dependency for a few lines.
5. One line a reader gets? One line. Otherwise: the minimum code that works.

Every complication needs a written reason. The smallest working diff wins; deletion beats addition.

## Hard rules

- **Never crash.** No `unwrap`/`expect`/`panic!`/`todo!`/`dbg!` in non-test code (lint-enforced via
  `#![cfg_attr(not(test), deny(...))]` in every crate root). `thiserror` in libraries, `anyhow` only in `main`.
- `unsafe_code` is `forbid`den workspace-wide (`[workspace.lints]`). The shell crate may need an exception —
  that requires an ADR with a written justification.
- **`trait` only with ≥2 real implementations.** Fixed variant sets are `enum`s
  (e.g. `InputBackend`, `Executor`). No traits "for the future", no traits for mocks:
  substitute at process boundaries (fake binaries in `PATH`, `BDROID_HOME=tempdir`, fixture trees).
- Files are the database: TOML (human-edited) + JSON (machine), always with `schema_version`
  and migrations from day one. No SQL, no new storage engines.
- Protocol types live only in `bdroid-proto`; TS types will be generated when the desktop app
  lands. Never hand-write copies of protocol/schema/CLI docs — generators will own them.
- One shared `paths` module; no path string literals outside it. At most six `BDROID_*` env vars
  (`BDROID_SOCKET`, `BDROID_HOME`, `BDROID_LOG`, `BDROID_NO_COLOR`, `BDROID_RUNTIME_DIR`, `BDROID_CATALOG_DIR`).
- Every external boundary (JSON/TOML/OTA/zip/socket) enforces a size limit at the door.
- Network lives only in `bdroidd`; `rootd` has no network, no arbitrary exec, and only operates on
  validated specs (see ADR-0002). Do not widen the rootd allowlist.
- Do not add download sources, pins, channels, or dependencies without explicit justification in the PR.
- Every non-trivial piece of logic ships with one runnable check (test, snapshot, proptest).
- Budgets per crate (LOC, transitive deps) are in `xtask/src/crates.rs`; growth past 150 % breaks CI.
  Raising a budget requires an ADR. `bdroid-rootd` is 4838/5000 LOC (97%): root operations go
  into the matching module (`instance`, `lifecycle`, `network`, `images`, `runtime`, `translator`,
  `install`, `admin`, `setup`); keep every file under 500 lines; do not raise its budget.

## Lanes (who writes what)

One writer per lane; other lanes request changes via PR. `bdroid-proto` has exactly one owner —
all other crates consume it.

| Lane | Owns |
|---|---|
| A | `bdroid-proto`, `bdroid-client`, `bdroid-core` |
| B | `bdroid-rootd` (every PR needs a human security review) |
| C | `bdroidd` |
| D | `bdroid-cli` + wizard |
| E | runtime bundles/patches, `data/` (pins: maintainer only) |
| F | `apps/desktop` (generated TS types, once that generator lands) |
| G | `bdroid-shell` |
| H | `xtask`, CI, docs generators |

## Process

- Conventional Commits, closed scope list (see CONTRIBUTING.md). One commit = one logical change.
- `cargo xtask ci` must be green on every PR; agents run it before declaring work done.
- Spike before commitment: an uncertain technology gets a timeboxed spike with success criteria and
  a fallback; each spike ends in an ADR.
- Documentation classes: ADRs/architecture by hand, short; reference docs generated;
  guides after the feature works. Do not create hand-written reference copies.

## Hygiene

The repository contains **no personal data and no maintainer host details**: no developer
machine specs (distro, kernel or driver version, GPU model/VRAM, RAM or disk size, monitor
refresh rate, desktop/compositor, usernames, home paths, e-mails, hostnames). Neutral
placeholders only: `alice`, `/home/user`, `example-gpu`, `<driver>`, `<version>`, `Arch`,
`120 Hz`. Live-test notes say "the host", never the actual machine. General compatibility
matrices (data/compat.toml) are allowed. English everywhere: code, docs, commits, UI strings
(UI is en/ru).
