# 0041 – Generated TypeScript bindings for the RPC contract

- **Status:** accepted
- **Date:** 2026-11-19
- **Decisions:** D5/D9 (UI stack), ADR-0005, ADR-0022 (budgets)
- **Gate:** the desktop replaces generated DTOs with a hand-written or differently generated contract

## Context

The launcher in ADR-0005 is a second client of `bdroidd`. Its Vue side needs the JSON-RPC
request/response types, the error envelope and the on-disk config shapes. Hand-writing
those types in TypeScript makes the wire contract a second source of truth: a renamed
Rust field compiles on both sides and fails only at runtime.

`bdroid-proto` already names `ts-rs` in the target architecture but has no derivation.
`ts-rs` cannot export during compilation: it needs a test or a binary to write files. The
desktop app itself does not exist yet, so this change lands the contract and its drift
gate first, as P0 of the desktop work.

The contract is 84 public DTOs today. One `cfg_attr` line per type is enough; aliases
(`GpuMode` legacy names) are wire-only and are not representable in the generated union.
JSON numbers are IEEE-754 doubles, so `u64` sizes must map to TypeScript `number`, not
`bigint`.

## Decision

Derive `ts_rs::TS` on every public DTO behind the optional `ts` feature. An ignored
`bdroid-proto` test exports all types with `with_large_int("number")`, writes an
`index.ts` barrel and is the only writer of `apps/desktop/src/api/generated/`.

`cargo xtask types` runs that test against the checked-in directory. `--check` exports
into `target/ts-bindings` and compares file names and contents; `cargo xtask ci` runs it
after the generated-doc check. A test scans `lib.rs` for top-level `pub struct`/`pub enum`
declarations and fails when one is missing from the export list.

Raise the `bdroid-proto` LOC budget from **1200 to 1400** to cover one attribute line per
DTO and the next desktop-facing types (events, operation progress, inventory). The
production-only metric, the 150 % failure threshold and the ADR requirement stay unchanged.

## Consequences

- `bdroid-proto` measures 1198/1400 (85 %) after the derivation; `xtask` 1089/1100 (99 %).
- `apps/desktop/src/api/generated/` is checked in and CI fails when it drifts from Rust.
- The default `bdroid-proto` graph stays lean; `ts-rs` is pulled only by the `ts` feature.
- Adding a public DTO now requires adding it to the export list and running `cargo xtask types`.
- The wire protocol does not change; `PROTOCOL_VERSION` remains 1.

## Alternatives

- **Hand-write TypeScript types** — drifts on the first rename and duplicates the wire.
- **Generate at build time via a build script** — a build script cannot write outside
  `OUT_DIR`, and checking generated files into the tree keeps reviews honest.
- **Generate JSON Schema and convert it** — adds a schema derivation to every DTO and a
  converter in `xtask`; `ts-rs` already knows the serde representation.
- **Put the exporter in a new binary** — costs proto budget and ships a tool nobody runs
  except the generator; a test keeps it behind `cfg(test)`.
