# 0022 – LOC budgets measure production code

- **Status:** accepted
- **Date:** 2026-11-04
- **Decisions:** D22 (proof rules), plan 08 §4 (budgets)

## Context

`cargo xtask loc` counted every `*.rs` line, including `#[cfg(test)]` modules. Two effects:

1. tests are charged against the same budget as shipped logic, so the budget discourages the
   tests the cross-cutting gate requires ("one runnable check per non-trivial branch");
2. `bdroid-rootd` reached 3749 lines, 843 of them tests (22 %). Its production code was 2906
   lines — already above the 2500 budget — and every new privileged operation pushed the
   measured crate towards the 150 % failure threshold, independent of test coverage.

The rootd surface grew for legitimate reasons between C2 and E: runtime install/remove,
setup/uninstall, image views, translator apply/remove, per-bridge firewall rules, docker-less
binderfs prepare and the install preflight. Read-only listing and resolution have since moved
to `bdroidd`/`bdroid-core` (ADR-0021).

## Decision

- The metric counts **production lines only**: a line is excluded when it belongs to a
  `#[cfg(test)]` item (`mod tests`, `test_support`, unit tests inside a module). A file over
  500 lines still warns on its raw size.
- `bdroid-rootd` budget: **2500 → 3000**. Production code was 2792 at the time of this ADR and
  2652 after the guest-cfg/firewall/D-Bus move, so the budget keeps ~12 % headroom while
  remaining the tightest crate. Other budgets stay as they are; their production counts are far
  below.
- The 150 % failure threshold and the ADR requirement for raising a budget stay.
- State directories that `bdroidd` reads (`/var/lib/bdroid` and its `runtimes`, `images`,
  `instances` children) are created 0755 by `setup`; the files stay root-owned.

## Consequences

- Adding tests never consumes a crate's production budget; the per-file 500-line warning still
  catches a test module that swallows a file.
- Rootd keeps a real ceiling on privileged logic instead of one it cannot meet without
  deleting the code that makes the product work.
- The metric is a line count, not a complexity measure: a dense line still costs one. Review
  of new rootd operations remains a security-review item, not a numbers game.

## Alternatives

- Keep counting tests and raise rootd to 3750: hides the production size and punishes tests.
- Move more rootd code out first: listing/resolution already moved; the remaining modules are
  the privileged operations themselves (`prepare`, `lifecycle`, `network`, `translator`,
  `setup`, `install`). Splitting them into a second privileged crate only moves lines.
