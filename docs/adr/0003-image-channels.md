# 0003 – Image catalog: official Android 13 channels only in v1

- **Status:** accepted
- **Date:** 2026-10-20
- **Decisions:** D3
- **Gate:** — (ATV channels are a v1.x expansion, not a gate)

## Context

The official Waydroid image is Android 13 (LineageOS 20), flavors VANILLA and GAPPS.
There is no official Android 11. ATV channels (A13–A17, GoogleTV/ATD) exist and are
attractive for TV apps but widen the compatibility matrix (input, shell UI, play
integrity questions).

## Decision

v1 ships **only official A13** (VANILLA/GAPPS) from the upstream OTA endpoints, with
a general channel mechanism: system and vendor channels are tracked independently,
manifests carry sha256, downloads are resumable and size-limited. Channels are data
(`data/channels.toml` in the signed release), not code.

## Consequences

- Support matrix is small and testable: one OS generation, two flavors.
- The channel abstraction is exercised in production from day one, so adding an ATV
  channel later is a data + support decision, not a rewrite.
- We do not mirror upstream: images are fetched, hashed and installed into
  root-owned storage by the admin flow.

## Alternatives

- **Ship A11/A15/ATV in v1** — matrix explosion for one maintainer.
- **Third-party image sources** — pinning and legal burden we do not want at P1.
- **No channel mechanism, hardcode A13** — the mechanism is ~50 LOC of data; cheaper
  than re-designing later.
