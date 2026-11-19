# 0042 – One `image.view` inventory RPC

- **Status:** accepted
- **Date:** 2026-11-19
- **Decisions:** D10 (JSON-RPC), ADR-0022 (budgets), ADR-0041 (generated bindings)
- **Gate:** a second client needs a different merge, or the catalog moves out of the daemon

## Context

`bdroid image list` merged `image.list`, `image.cached.list` and `image.catalog` in the CLI:
installed and cached layers, plus the OTA catalog, keyed by image id and annotated with the
instances bound to it. `bdroid library` repeated part of that merge. The desktop launcher is a
second client of the same contract (ADR-0005); if it repeated the merge, every layer rule and
every "used by" change would live twice.

The daemon already owns all three inputs. One read RPC is enough: rows carry `installed`,
`cached`, `available` and `used_by` (instance ids), while `source`, `from_cache` and
`catalog_error` describe the catalog half. A catalog failure still returns the local rows, as
the CLI did.

## Decision

Replace the three read methods with `image.view`. Its parameters select the catalog
(`local`, `refresh`, `android_version`, `arch`, `base`); CLI-only filters stay in the CLI.
Remove `image.catalog`, `image.list` and `image.cached.list` from the daemon dispatch table and
`hello.features`.

Raise the `bdroidd` LOC budget from **6000 to 6200**. The merge moved from the CLI
(5699 → 5576 lines) and the client (625 → 612) into the daemon (5952 → 6058). Splitting the
merge into a separate service would add a process and a second socket for one read call.

## Consequences

- `image.view` is the only image inventory read; writes (`image.download*`, `image.use`) stay.
- `ImageInfo` replaces `instances: usize` with `used_by: Vec<String>` and adds the layer flags.
- An unreachable catalog is data (`catalog_error`), not a failed request; local rows survive.
- The desktop imports `ImageView` from the generated bindings instead of merging three lists.
- The production-only metric and the 150 % failure gate are unchanged.

## Alternatives

- **Keep the three methods and merge in Vue** — the duplication this ADR removes.
- **Return the three lists in one envelope** — smaller daemon diff, same client-side merge.
- **Put inventory in rootd** — rootd owns privileged bytes only; listing already lives in
  `bdroidd` (ADR-0022 layout).
