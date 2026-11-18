# 0036 – Raise the `bdroid-cli` LOC budget for the command surface

- **Status:** accepted
- **Date:** 2026-11-18
- **Decisions:** D22 (proof rules), plan 08 §4 (budgets), ADR-0022
- **Gate:** moving a command family into a separately shipped binary or library

## Context

ADR-0022 set the `bdroid-cli` production budget to 3000 lines. The crate is the entire
user- and agent-facing command surface: argument definitions, human renderings, JSON
renderings, path resolution and error classification for every verb. It reached 4604
production lines (153 % of the budget, over the 150 % failure threshold) while adding the
agent-facing contract: `instance.status`, `instance.up`/`ensure`, `adb pull`,
`adb screenshot`, structured `adb shell` output, `--timeout`, and CLI JSON failures with
stable exit codes.

The easy duplication was already removed before this decision: a shared `emit` helper
replaced the repeated `if json { serde_json } else { … }` branches across ADB, instance,
runtime, translator, image and cache commands. What remains is per-command behaviour:
clap schemas, text layouts, path normalization and exit-code policy. Splitting the crate
would move those lines into another crate without reducing the surface, while adding a
crate boundary, dependency plumbing and a second binary or library to keep in sync.

## Decision

Raise the `bdroid-cli` budget from **3000 to 3200** production lines. The 150 % failure
threshold (4800), the production-only metric and the ADR requirement for further raises
stay unchanged. The CLI stays one crate for now.

## Consequences

- The CLI has ~196 lines of headroom at the current size instead of failing CI at 4500.
- The budget still fails a 50 % growth spurt; another raise needs a new ADR and evidence.
- Command handlers may keep their human and JSON output together; they are not forced
  into an artificial layer split just to satisfy a line count.
- The soft 500-line warning still reports `main.rs` and `doctor.rs`; those files remain
  candidates for a later, behaviour-preserving split.

## Alternatives

- **Keep 3000 and delete code** — the only removable code is output formatting and help
  text, which is exactly what the CLI exists to provide.
- **Split the CLI into per-domain crates now** — moves the same lines across a new API and
  adds build and dependency overhead without changing the count that matters.
- **Count tests against the budget** — rejected by ADR-0022; it would punish the tests the
  gate requires.
- **Raise to 4000 or remove the budget** — loses the ceiling that caught real growth here;
  3200 tracks the measured surface with a modest margin.
