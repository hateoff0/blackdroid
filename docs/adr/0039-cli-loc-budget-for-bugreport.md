# 0039 – Raise the `bdroid-cli` LOC budget for the bug-report bundle

- **Status:** accepted
- **Date:** 2026-11-19
- **Decisions:** D22 (proof rules), plan 08 §4 (budgets), ADR-0022, ADR-0036, ADR-0037, ADR-0038
- **Gate:** moving diagnostics collection into a separately shipped binary

## Context

ADR-0038 raised the `bdroid-cli` budget from 5200 to 5400 for log access and left about
20 lines of headroom. The crate now measures 5379 production lines: `bdroid logs` and
the published error kinds consumed the raise.

The next agent gap is evidence collection for a failure report. An agent that hits a bad
create, start or session has to gather the CLI contract, the instance registry, the user
config and the matching log tails by hand, then invent a directory layout and an inventory.
A `bdroid bugreport` command makes that one bounded step. It needs path resolution,
existing-directory refusal, optional-file handling, SHA-256 inventory entries, a human
renderer and a JSON renderer — about 200 production lines including the module tests.

The bundle must work when the daemon is down, which is the common failure case. Collection
therefore reads local files and never calls RPC, like `bdroid logs`.

## Decision

Raise the `bdroid-cli` budget from **5400 to 5700** production lines. The 150 % failure
threshold (8550), the production-only metric and the ADR requirement for further raises
stay unchanged. Bug reports remain a local, read-only CLI concern.

## Consequences

- The crate measured 5593 lines after the bundle; the later admin/verify JSON fix took it
  to 5678 (99%), leaving roughly 22 lines before the next ADR.
- The default output is `./bdroid-bugreport`; an existing path is refused with
  `E_EXISTS` instead of being merged into or overwritten.
- Each log contributes at most the newest 200 lines; `manifest.json` records the path,
  size, SHA-256 and truncation flag of every file, plus the logs that could not be read.
- An unreadable rootd log is skipped and listed in the manifest rather than failing the
  whole bundle, because `/var/lib/bdroid/logs/rootd.log` is usually readable by non-root
  users but not guaranteed.
- The bundle is a directory, not an archive. Reviewing files before sharing is explicit;
  an archive format and redaction stay deferred.
- The soft 500-line warnings are unchanged; `main.rs`, `instance.rs` and `doctor.rs`
  remain candidates for a behaviour-preserving split.

## Alternatives

- **Collect through the daemon** — makes diagnosis depend on the component being diagnosed
  and grows `bdroidd` (5938/6000).
- **Shell out to `bdroid doctor` and `bdroid logs`** — adds a process boundary, duplicates
  the output capture and still needs the manifest code.
- **Write a tarball** — hides the contents from the review the privacy warning asks for and
  adds archive handling to a command that should stay small.
- **Raise to 6000 now** — loses the ceiling chosen by ADR-0037 and ADR-0038; 5700 tracks
  this measured change.
