# Product plan

This directory is the working design for the path from the current live A/B core to `0.1`
and later. It is deliberately more concrete than the architecture contract and less formal
than an ADR: schemas, algorithms, UI flows and acceptance criteria live here; decisions that
change the contract become ADRs. Implemented status is always [`../status.md`](../status.md).

| Document | Covers |
|---|---|
| [`daemon.md`](daemon.md) | processes, state, JSON-RPC catalog, errors, supervision, config |
| [`instances.md`](instances.md) | instance schema, lifecycle, ADB, translators, data and cleanup |
| [`runtime-images.md`](runtime-images.md) | runtime bundles C2/C3, image sets C4, GPU renderers D |
| [`keymaps.md`](keymaps.md) | scrcpy-mask profile format, controllers, `wl_touch` injection |
| [`ux.md`](ux.md) | CLI tree, JSON/exit codes, desktop flows, error surfaces |
| [`setup-testing.md`](setup-testing.md) | setup/install/uninstall, fake/live tests, evidence |

The phase order and acceptance gates are in [`../roadmap.md`](../roadmap.md). Current
implementation and the fake/live boundary are in [`../status.md`](../status.md). Decisions:
[`../adr/`](../adr/).

## Planning rules

- A phase is not done because code compiles. It is done when the acceptance in the roadmap
  has a runnable check and evidence, and `status.md` says what is live and what is fake.
- No phase may add a second source of truth: protocol DTOs live in `bdroid-proto`, instance
  schema in `bdroid-proto`, runtime/image manifests in their documented files.
- A blocked phase is stated as blocked with the missing external artifact; it is not replaced
  by a fake acceptance path.
- The shell/desktop never enter the critical path before the CLI can create, start, install
  an APK and install a translator on a real host.
