# 0049 – Rebase the LOC budgets on shipped code

- **Status:** accepted
- **Date:** 2026-11-25
- **Decisions:** ADR-0022 (LOC metric, ADR required to raise), ADR-0040 (xtask budget),
  ADR-0041 (proto budget), ADR-0043 (daemon budget), ADR-0044 (client budget),
  ADR-0047 (launcher bridge budget)
- **Gate:** a crate that needs its budget raised again before `0.1.0`, or a split that moves
  logic out of `bdroid-core`

## Context

The budgets in `xtask/src/crates.rs` were written in the plan phase, before the crates
existed. Every crate that shipped grew past its estimate, and seven of eleven now report
over 100 % (`cargo xtask loc`, this table measured with the metric corrected as described
below):

| Crate | production LOC | old budget | used |
|---|---:|---:|---:|
| bdroid-proto | 1419 | 1400 | 101 % |
| bdroid-core | 4068 | 3000 | 135 % |
| bdroid-client | 818 | 800 | 102 % |
| bdroidd | 6608 | 6600 | 100 % |
| bdroid-rootd | 4739 | 5000 | 94 % |
| bdroid-cli | 5793 | 5700 | 101 % |
| bdroid-panel | 495 | 1000 | 49 % |
| bdroid-shell | 5618 | 5500 | 102 % |
| bdroid-pointer | 357 | 1200 | 29 % |
| src-tauri | 461 | 600 | 76 % |
| xtask | 1298 | 1100 | 118 % |

`bdroid-core` at 135 % sits one working day from the 150 % failure gate, so an ordinary
feature would turn CI red without anyone making a structural decision. The same happened
before this ADR to `proto`, `client`, `bdroidd`, `cli` and `src-tauri`, each of which needed
its own raise (ADR-0041, -0044, -0043, -0039, -0047): one ADR per crate, one per release.

The metric itself was also wrong. `cargo xtask loc` skips `#[cfg(test)]` *items*, but a test
module in its own file (`#[cfg(test)] mod tests;` plus `tests.rs`) carries no attribute, so
five such files were counted as product: `bdroid-core/src/keymap/profile/tests.rs`,
`bdroid-shell/src/shell/{gamepad,keymap}/tests.rs`, `bdroidd/src/{images,shell}/tests.rs` —
3136 counted lines of test code. Any budget table refreshed against the fixed metric is a
re-baseline anyway.

## Decision

Rebase the budgets on the shipped tree with about 15 % headroom, and state the corrected
metric: production lines are `*.rs` lines outside `#[cfg(test)]` items **and** outside files
reachable only through a `#[cfg(test)] mod` declaration.

| Crate | new budget | used after this change |
|---|---:|---:|
| bdroid-proto | 1700 | 83 % |
| bdroid-core | 4800 | 84 % |
| bdroid-client | 1000 | 81 % |
| bdroidd | 7600 | 86 % |
| bdroid-rootd | 5500 | 86 % |
| bdroid-cli | 6600 | 87 % |
| bdroid-shell | 6600 | 85 % |
| xtask | 1500 | 86 % |

`bdroid-panel` (1000), `bdroid-pointer` (1200) and `src-tauri` (600) keep their budgets: they
are under them. The 150 % failure threshold, the 500-line soft warning and the ADR
requirement for a further raise (ADR-0022) are unchanged.

## Consequences

- No crate is over budget, so a normal feature no longer risks tripping the gate; every crate
  lands between 81 % and 87 %, which keeps the next raise a decision instead of a formality.
- The budgets stop being a plan estimate and become a measured ceiling. `docs/development.md`
  and `docs/architecture.md` §4 carry the new numbers.
- Files over 500 lines still warn — 21 of them across the workspace. This ADR does not
  address that: a soft warning is the pressure toward splitting a file, and a budget is the
  pressure toward splitting a crate. The two levers stay separate.
- `cargo xtask loc` reports lower totals than it used to for the five crates that own a
  test-only file. Anything quoting an old LOC number in a commit message or an ADR is now
  stale; the tool output is the ground truth.

## Alternatives

- **Split `bdroid-core`** (the keymap schema into its own crate) — moves no logic and adds a
  dependency edge; `core` is pure and dependency-light, and 4.1k lines of shared vocabulary
  in one crate is the shape the architecture already describes.
- **Keep the old budgets and let CI fail at 150 %** — the failure would land on the next
  unrelated pull request, where the reviewer has no decision to make.
- **Delete code to fit 3000** — the features are shipped, live-tested and covered; cutting
  them to preserve a plan-era number is the same decision in the other direction, without
  the ADR.
