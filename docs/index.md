# Documentation map

Three doc classes (not yet formalized by an ADR): **decisions** (hand-written, short — change only
via a new ADR), **reference** (generated from code, never hand-written), **guides** (hand-written,
short, written when the feature works).

| Doc | Audience | Status |
|---|---|---|
| [`status.md`](status.md) | everyone — implemented vs planned, with the fake/live boundary | ✅ current |
| [`roadmap.md`](roadmap.md) | everyone — phases, dependencies, acceptance, release milestones | ✅ current |
| [`plan/`](plan/README.md) | developers — daemon/instances/runtime/images/keymaps/UX/setup/testing plans | ✅ current |
| [`architecture.md`](architecture.md) | developers | target contract + current boundary; changes only via ADR |
| [`adr/`](adr/) | developers — decision records 0001…0050 (`0008`–`0016` were never used, gaps unassigned; template: [adr/template.md](adr/template.md)) | ✅ current |
| [`development.md`](development.md) | developers — env setup, xtask tasks, dev daemon run, budgets | ✅ current |
| [`install.md`](install.md) | users — clean-host prerequisites, setup, first guest | ✅ current (setup gaps in [`plan/setup-testing.md`](plan/setup-testing.md)) |
| [`faq.md`](faq.md) | users — VM, GPU, ADB, X11, data layout, firewall, removal | ✅ current |
| [`release.md`](release.md) | maintainers — version policy, artifact contents, publishing to GitHub Releases | ✅ current |
| [`protocol.md`](protocol.md) | integrators — generated RPC method reference | ✅ current (generated) |
| [`data-formats.md`](data-formats.md) | users/integrators — generated JSON Schema for the on-disk files | ✅ current (generated) |
| [`cli.md`](cli.md) | users/integrators — generated command reference, options and exit codes | ✅ current (generated) |
| [`../CHANGELOG.md`](../CHANGELOG.md) | users — release notes, newest first | ✅ current |
| `troubleshooting.md` | users — table from error/doctor catalog + notes | P1 (generator + C) |
| `gpu.md` | users — backends, NVIDIA modes, compat matrix from `data/compat.toml` | P1 (generator + C) |
| `runtime-bundles.md` | maintainers — bundle build, patch rebase, drift watch | P1 |
| `design/` (brandbook, tokens.css, icons) | UI authors | P2 |
| `shell.md`, `keymaps.md` | users/maintainers | P3 / P5 |

Rules: reference docs are generated and never hand-written. `cargo xtask docs` writes
[`cli.md`](cli.md) from `bdroid schema`, [`protocol.md`](protocol.md) from the daemon and
rootd dispatch tables, and [`data-formats.md`](data-formats.md) from the serde types in
`bdroid-proto` and `bdroid-core`; `cargo xtask ci` fails when any checked-in file is stale.
Guides use "you", present tense, superlatives banned, numbers test-verified
or marked "≈"; every code block is runnable or labeled `text`. `status.md` is the only place
that claims implementation state, and it must distinguish live from fake-fixture evidence.
Guides show commands that actually run on the current build; a command a shipped `next:`
hint prints must match this documentation.

The README exists twice: [`../README.md`](../README.md) (English, canonical) and
[`../README.ru.md`](../README.ru.md) (Russian). They change in the same commit. The product
docs stay English-only; a translation links back here.
