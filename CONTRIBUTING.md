# Contributing

Thanks for spending cycles here. This project is a container-based Android runtime for Linux
(see `README.md`, `docs/architecture.md`). AI agents: read `AGENTS.md` first.

## Dev environment

- `rustup` (toolchain pinned in `rust-toolchain.toml`), `cargo`, `bun` (for `apps/desktop`).
- `cargo install cargo-deny` — CI enforces license/advisory checks.
- Clone, then `cargo xtask hooks install` (installs `commit-msg` + `pre-push` hooks).
- `cargo xtask ci` must be green.

## First change

Pick the next phase in [`docs/roadmap.md`](docs/roadmap.md); the current state and the
fake/live boundary are in [`docs/status.md`](docs/status.md). For anything that changes the
protocol or the target contract, propose it as an ADR first (`docs/adr/template.md`) —
protocol changes are expensive, code is cheap.

## Commit format (enforced by `cargo xtask commit-lint`)

`<type>(<scope>)<!>: <subject>`

- types: `feat fix docs style refactor perf test build ci chore revert`
- scopes (closed): `proto core client daemon rootd cli shell desktop runtime images translators
  gpu install xtask data docs ci deps release`
- subject: imperative mood, lowercase, no trailing period, ≤ 72 chars
- breaking changes: `feat(proto)!:` + `BREAKING CHANGE:` footer + schema/proto version bump + migration

```
feat(daemon): add instance.start sequence with rollback on failure
fix(images): resume download when Content-Range is missing
docs(adr): record decision to wrap upstream NVIDIA setup script
```

PRs are squash-merged; the squashed subject must lint too (CI checks it).

## Definition of Done (per PR)

1. `cargo xtask ci` green (fmt, clippy `-D warnings`, tests, cargo-deny, LOC/dep budgets).
2. New non-trivial logic has at least one runnable check.
3. No new single-implementation `trait`; new dependencies justified in the PR description.
4. Protocol/schema changes: snapshots and migrations updated.
5. Docs: reference parts regenerated, hand-written parts limited to ADRs and guides.
6. User-visible change: one `CHANGELOG.md` line under `Unreleased`, and the two READMEs
   (`README.md`, `README.ru.md`) updated in the same commit when the change is user-facing.
7. No personal data in the diff (see `AGENTS.md` hygiene).

## Releases

[`docs/release.md`](docs/release.md) is the whole procedure: version bump, `CHANGELOG.md`,
`cargo xtask package`, tag `v<version>`, and what goes on the GitHub Release. Do not tag a
branch whose `docs/status.md` claims more than its evidence supports.

## Style

- Rust: edition 2024, `rustfmt` defaults, `thiserror` in libraries / `anyhow` in `main` only.
- `bdroid-core` is pure: no I/O beyond plain file parsing, no network, no process spawning.
- Comments state the *why* the code cannot show, in one line. No commented-out code.
- Frontend (P2): Vue 3 Composition API, TS strict, shadcn-vue, Tailwind 4, vue-i18n.

## Asking for help

Open an issue. Security issues: see `SECURITY.md` — do not open a public issue.
