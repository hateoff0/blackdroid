# Documentation map

Three doc classes (ADR-0013 will formalize): **decisions** (hand-written, short — change only
via a new ADR), **reference** (generated from code, never hand-written), **guides** (hand-written,
short, written when the feature works).

| Doc | Audience | Status |
|---|---|---|
| [`architecture.md`](architecture.md) | developers | ✅ P0, changes only via ADR |
| [`adr/`](adr/) | developers — decision records 0001…0005 (template: [adr/template.md](adr/template.md)) | ✅ P0 |
| [`development.md`](development.md) | developers — env setup, xtask tasks | ✅ P0 |
| [`../spikes/`](../spikes/) | developers — spike reports S1–S5 (kept outside this repo) | P0, as spikes land |
| `protocol.md` | integrators — intro + generated method reference | P1 (generator) |
| `data-formats.md` | users/integrators — schemas, tables from `schemars` | P1 (generator) |
| `cli.md`, man pages, completions | users — from clap | P1 (generator) |
| `install.md` | users | P1 |
| `troubleshooting.md` | users — table from error/doctor catalog + notes | P1 (generator + C) |
| `gpu.md` | users — backends, NVIDIA modes, compat matrix from `data/compat.toml` | P1 (generator + C) |
| `runtime-bundles.md` | maintainers — bundle build, patch rebase, drift watch | P1 |
| `design/` (brandbook, tokens.css, icons) | UI authors | P2 |
| `shell.md`, `keymaps.md` | users/maintainers | P3 / P5 |
| `release-checklist.md` | maintainers | P6 |

Rules: reference docs are generated (`cargo xtask docs`, CI `docs --check` = diff fails);
guides use "you", present tense, superlatives banned, numbers test-verified or marked "≈";
every code block is runnable or labeled `text`.
