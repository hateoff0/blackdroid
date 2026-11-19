# 0037 – Raise the `bdroid-cli` LOC budget for the agent contract

- **Status:** accepted
- **Date:** 2026-11-19
- **Decisions:** D22 (proof rules), plan 08 §4 (budgets), ADR-0022, ADR-0036
- **Gate:** moving a command family into a separately shipped binary or library

## Context

ADR-0036 raised the `bdroid-cli` production budget from 3000 to 3200 after the crate
reached 4604 lines while gaining `instance.status`, idempotent `instance.up`/`ensure`,
`adb pull`, `adb screenshot`, structured `adb shell` output, `--timeout` and
JSON failures. It left the 150 % failure threshold in place and required a new ADR for
another raise.

The agent contract then grew further without adding a separate command family:

- structured `adb install`/`uninstall` results with `--exit-code`;
- typed `ip`/`serial` identity and `bytes`/`sha256` on artifacts;
- `adb push` and `adb ui dump --out`;
- `display_mode`, `adb_ip`, `adb_serial` and `foreground` in `status`/`info`;
- `bdroid wait --foreground`;
- the matching clap schemas, host-path normalization, human renderers and JSON
  renderers for each of those verbs.

The crate now measures 4793 production lines, which is 149 % of 3200 and one line below
the CI failure threshold. `bdroid reset --data` and the remaining self-description work
would cross it immediately.

The easy duplication remains removed: a shared `emit` helper handles the JSON/human
branch, and the command handlers differ only in their actual behaviour. Moving handlers
into another crate would move the same schema and renderer lines behind a new boundary
without shrinking the surface, while adding dependency plumbing and a second artifact to
keep in sync.

## Decision

Raise the `bdroid-cli` budget from **3200 to 5200** production lines. The 150 % failure
threshold, the production-only metric and the ADR requirement for further raises stay
unchanged. The CLI stays one crate.

## Consequences

- The crate sits at 92 % of its budget with about 400 lines of headroom for the remaining
  agent surface, instead of failing CI on its next command.
- The 150 % gate still fails a runaway CLI at 7800 lines; another raise again needs an ADR
  with measured evidence.
- Human and JSON renderers stay next to the clap definition they serve; no artificial
  split is introduced solely to satisfy the counter.
- The soft 500-line warnings still name `main.rs`, `instance.rs` and `doctor.rs`; those
  files remain candidates for a behaviour-preserving split.

## Alternatives

- **Split the crate now** — relocates the same lines, adds a crate boundary, dependency
  plumbing and a second artifact, and leaves the total surface unchanged.
- **Cut renderers or help text** — that is the user- and agent-facing product, not
  incidental code.
- **Raise to 6000 or remove the budget** — loses the ceiling that caught this growth;
  5200 tracks the measured surface with a deliberate margin.
- **Wait for the failure threshold and then raise** — leaves CI red between two
  independent changes and forces an unrelated emergency edit.
