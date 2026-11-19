# 0040 – Raise the `xtask` LOC budget for the data-format reference

- **Status:** accepted
- **Date:** 2026-11-19
- **Decisions:** D22 (proof rules), plan 08 §4 (budgets), ADR-0022, ADR-0013 (generated reference docs)
- **Gate:** a renderer that emits field tables instead of the schemas themselves

## Context

`xtask` measured 999 of its 1000 production lines before this change. `cargo xtask docs`
already renders `docs/cli.md` from `bdroid schema` and `docs/protocol.md` from the daemon
and rootd dispatch tables. The remaining P1 reference is `docs/data-formats.md`: the four
on-disk files an integrator or agent edits — `instance.toml`, `config.toml`, `runtime.toml`
and `image.toml`.

Hand-writing that page is barred by AGENTS.md. The schemas belong next to the serde types,
so `bdroid-core` now aggregates four `schemars` schemas (behind an optional `schema`
feature) and publishes them under `bdroid schema`; `xtask` only renders the page. The
renderer — page header, per-format version line and a pretty JSON block — is 29 production
lines.

The schemas add six transitive dependencies only to builds that ask for the feature. The
default graphs stay at proto 11, core 25, client 12, daemon 34, rootd 34, pointer 40;
`bdroid-cli` goes from 47 to 53 of 100 because `bdroid schema` is the one consumer.

## Decision

Raise the `xtask` budget from **1000 to 1100** production lines. The 150 % failure
threshold, the production-only metric and the ADR requirement for further raises stay
unchanged. Keep the schema definitions in `bdroid-proto`/`bdroid-core`; do not move them
into `xtask`.

## Consequences

- `xtask` measures 1028 lines (93 % of 1100) after the generator.
- `cargo xtask docs` owns three generated files, and `cargo xtask ci` fails when any of
  `docs/cli.md`, `docs/protocol.md` or `docs/data-formats.md` drifts.
- Schema derivation is opt-in: `bdroid-proto` and `bdroid-core` keep a lean default graph,
  and only `bdroid-cli` enables the `schema` feature.
- `bdroid-proto` measures 1109/1200 and `bdroid-core` 3856/3000; the core overage remains
  below the 150 % gate and is unchanged in kind.

## Alternatives

- **Hand-write the page** — banned by AGENTS.md; it drifts on the first field rename.
- **Render field tables instead of schemas** — needs a recursive `$defs` renderer and
  roughly twice the code for a page an agent reads as JSON anyway.
- **Put the renderer in `bdroid-cli`** — 21 lines of headroom remain there (5679/5700),
  and a CLI command should not write repository docs.
- **Raise to 1200 now** — 1100 leaves about 70 lines, enough for one more small generator;
  a larger jump would hide future growth.
