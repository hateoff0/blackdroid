# 0021 – Runtime and patch manager

- **Status:** accepted (C1–C3, image C4 and setup E implemented; mixed images, capability
  resolution and desktop C5 pending)
- **Date:** 2026-10-28
- **Decisions:** D1 (runtime bundles and patch set), D3 (images), D18 (GPU modes), D22 (proof rules)
- **Depends on:** ADR-0001 (runtime bundles), ADR-0006/0020 (universal families and mode mixing)

## Context

A runtime is not a GPU mode. blackdroid ships two Waydroid runtime families:

- `mesa`: upstream Waydroid + the multi-instance patch set, Mesa on AMD/Intel;
- `nvidia`: the WDN precondition + the multi-instance set, NVIDIA A–G.

The runtime is now an installed, versioned, hash-verified artifact. The remaining product
gaps are mixed images, capability resolution, and desktop UX. C2–C3 live evidence
exists on a real Waydroid A/B host; C4 live binding passed; C5 is open.

This ADR fixes the domain model, storage, API, failure semantics, CLI and desktop UX.

## Decision

### 1. Terms

| Term | Meaning |
|---|---|
| **Runtime bundle** | Immutable installed Waydroid tree + `runtime.toml` + `SHA256SUMS`. The code that `rootd` executes. |
| **Runtime family** | `mesa` or `nvidia`; selects the patch-set shape and GPU capability set. |
| **Patch set** | Provenance metadata inside a bundle: release label, ordered patches, feature versions, resulting tree. The tree hash is the only content identity. Never applied at runtime. |
| **Image set** | `system` + `vendor` image IDs an instance boots. A/B use an NVIDIA vendor image; C–G use the official one. |
| **Instance binding** | `instance.toml` records `runtime_id`, `image_system`, `image_vendor`. |
| **Default runtime** | User preference in `~/.config/bdroid/config.toml`; not a mutable root symlink. |

`runtime_id` is `blackdroid-<family>-<release>` (for example `blackdroid-nvidia-0.0.0`).
The patch tree hash is the content identity; the release label and bundle ID are human-facing.
The same ID with another `bundle_sha256` is refused, never silently replaced.

### 2. Manifest

Every bundle contains `runtime.toml`:

```toml
schema_version = 2
id = "blackdroid-nvidia-0.0.0"
family = "nvidia"                       # mesa | nvidia
waydroid_version = "1.6.3"
base = "a33a5c0b31d89d6ce687381104b30aff4dd2d330"
entry = "waydroid/waydroid.py"
python = "/usr/bin/python3"             # package-provided interpreter, not user input

[patch_set]
name = "blackdroid-patches-0.0.0"
tree = "3e15dde6cc1c20aa19a5fcad58286185dd55d008"
features = { "instance-images" = 1, "data-image" = 2, … }

[wdn]                                    # optional; nvidia family only
version = "0.2.0"
precondition_sha256 = "…"

capabilities = ["multi-instance", "mesa"]          # or nvidia-prolapse, glibc-shim, venus
modes = ["M"]                                     # or A..G
images = { system = "official-a13", vendor = "official-a13" }

bundle_sha256 = "…"                       # over the complete bundle tree
```

The payload also contains `patches.json` with the same `set`, `tree`, `waydroid_version` and
`features`; install refuses a manifest and runtime that disagree.

Rules:

- `schema_version` is mandatory; unknown versions are refused.
- `mesa` must not carry `wdn` or NVIDIA capabilities.
- `nvidia` must carry a WDN version and at least one NVIDIA GPU capability.
- `modes` must be a subset of the family's capability set.
- `images` may name a set or a choice (`any`); the resolver must produce a concrete image.
- `entry` is a relative path; `..`, absolute paths and symlinks are refused.
- `SHA256SUMS` covers every payload file except itself and `runtime.toml`, including
  `patches.json`; `bundle_sha256` is the hash of `SHA256SUMS`. The manifest is the trusted
  description, not self-hashed; release signatures cover it. A mismatch in any payload file
  aborts atomically.
- `tree` is the git tree of the applied series and the only content identity. `features`
  maps stable feature IDs to the version that provides them; the daemon requires minimum
  versions (`instance-images ≥ 1`, `private-root ≥ 1`, `data-image ≥ 2`).

### 3. Storage

```
/var/lib/bdroid/runtimes/<id>/          root:root 0750, immutable after install
  runtime.toml
  SHA256SUMS
  waydroid/…
/var/lib/bdroid/runtimes/.staging/<uuid>/   root:root 0700, removed on failure
/var/lib/bdroid/images/<image-id>/      root:root 0555
  system.img / vendor.img
  image.toml
/var/lib/bdroid/instances/<name>/       root:root 0750
  instance.toml                          schema_version = 2
/var/lib/bdroid/cache/                  root:root 0700, downloaded release assets
~/.config/bdroid/config.toml            user: runtime_default, UI preferences
```

- No `current` symlink. Every instance names its runtime; the default is a user preference.
- A bundle directory is written to `.staging`, fsynced, hash-checked, then renamed into
  `runtimes/<id>` in one step.
- Removal deletes only an unreferenced bundle. A referenced bundle is refused, not orphaned.

### 4. Instance binding and lifecycle

`instance.toml` schema 2 replaces the absolute `[runtime]` block:

```toml
schema_version = 2
instance.name = "gaming"
runtime_id = "blackdroid-nvidia-0.0.0"
image_system = "official-a13"
image_vendor = "nvidia-a13"
display.mode = "shell"
display.scale = "stretch"
adb.port = 5555
translator = "none"
```

- `instance.prepare` resolves and validates the binding before touching Waydroid.
- Switching runtime/image is allowed only while stopped; the operation records the previous
  binding for `runtime rollback`.
- `instance.delete` does not remove bundles/images.
- A hand-edited instance with an unknown runtime/image is **Broken** in `bdroid ls` with the
  remedy, never silently repaired.
- Schema 1 (absolute `[runtime]`) migrates when the path is an installed bundle; otherwise it
  becomes Broken with “reinstall the runtime or recreate the instance”.

### 5. Resolution and capabilities

Resolution is explicit and ordered:

1. requested `runtime_id` (CLI/instance), else default runtime, else host recommendation;
2. family must match the host GPU: `nvidia` requires an NVIDIA render node and WDN state;
   `mesa` is the default for AMD/Intel and is allowed on NVIDIA only with Mesa/software;
3. `mode` must be in `runtime.toml.modes`;
4. image set must satisfy `images`; A/B require an NVIDIA vendor image; C–G require official;
5. WDN host assets (roots/venus) and package prerequisites are checked before start.

No fallback from NVIDIA to software without an explicit user choice. Every refusal carries
`E_PRECONDITION` and a remedy (`bdroid runtime list`, `bdroid image install …`, `bdroid setup`).

### 6. Operations and API

`bdroidd` (user):

| Method | Behaviour |
|---|---|
| `runtime.list` | installed bundles with family, version, features, modes, validity, usage, default |
| `runtime.status` | manifest + host validation + referencing instances |
| `runtime.patches` | base, patch-set name/tree/features (read-only) |
| `runtime.default.set` | user preference; no root |
| `instance.runtime.set` | requires stopped instance; validates and records previous binding |
| `instance.runtime.rollback` | previous binding only if still installed |
| `runtime.install` | starts the admin flow: `pkexec bdroid-rootd admin runtime.install <bundle>` |
| `runtime.remove` | starts the admin flow; refused if referenced |

`bdroid-rootd` (root, closed set): `runtime.install`, `runtime.remove`, `runtime.status`.
`runtime.install` accepts only a local release asset/bundle path from the admin command, validates
hashes and writes atomically. No network. `runtime` paths never come from the socket.

### 7. CLI UX

```
$ bdroid runtime list
ID                              FAMILY   VERSION  FEATURES  MODES  STATUS
blackdroid-nvidia-0.0.0         nvidia   1.6.3    31        A–G    installed, default
blackdroid-mesa-0.0.0           mesa     1.6.3    31        M      in use by 2

$ bdroid runtime status blackdroid-nvidia-0.0.0
family:      nvidia
waydroid:    1.6.3
patch set:   blackdroid-patches-0.0.0, tree 3e15dde…, 31 features
wdn:         0.2.0
modes:       A B C D E F G
images:      system official-a13, vendor nvidia-a13|official-a13
validation:  PASS, host NVIDIA render node present
instances:   gaming, work

$ bdroid runtime install ./blackdroid-nvidia-0.0.0.tar.zst
verify manifest… verify tree… check host… install
admin authorization required (pkexec)
installed blackdroid-nvidia-0.0.0

$ bdroid runtime remove blackdroid-mesa-0.0.0
refused: in use by 2 instances; stop and rebind them first

$ bdroid runtime use gaming blackdroid-nvidia-0.0.0
refused: gaming is running; stop it first
$ bdroid stop gaming
$ bdroid runtime use gaming blackdroid-nvidia-0.0.0
updated gaming: runtime blackdroid-nvidia-0.0.0 (previous kept for rollback)
```

Readers accept `--json`. Errors use stable kinds plus a one-line hint. Install shows phases:
`verify manifest`, `verify files`, `check host`, `activate`; failures leave no partial bundle.

`bdroid create`:

- default `--runtime auto` resolves by host GPU and installed bundles;
- `--runtime <id>` is explicit and validated;
- advanced `--mode` is refused if the selected runtime cannot express it;
- the summary prints runtime, mode, image set and “applies next start” when relevant.

### 8. Desktop UX

- **Settings → System → Runtime**: cards grouped by family, badges `default`, `in use`,
  `broken`, `update available`; actions `Set default`, `Details`, `Remove` (disabled with a
  reason while referenced), `Install…` (admin prompt).
- **Create instance wizard**: GPU backend detected; runtime is a single “recommended” line;
  expert collapsible lists installed runtimes and modes. No raw IDs in the main path.
- **Instance details**: runtime, image set, mode, “switch requires stop”; `Rollback` only when
  a previous installed binding exists; broken binding shows the remedy.
- **Error surface**: human sentence, remedy button (`Open runtime manager`, `Install runtime`,
  `Run setup`), copyable JSON details; never a traceback.
- **No silent updates**: an installed bundle never mutates; updates install a new ID and the
  instance keeps its binding until the user applies it.

### 9. Security

- Bundles are root-owned and installed only through the admin one-shot; no socket client can
  supply a path.
- Validation: schema, family, hashes, entry path, no symlinks, ownership, Python entry exists,
  `waydroid --version`, `patches.json` set/tree/feature versions, mode/GPU prerequisites.
- `rootd` executes the bundle's entry with the manifest's interpreter only; no arbitrary exec.
- `runtime.remove` refuses referenced bundles and the default if it is the only runtime.
- Images are root-owned; `image.install` is admin. Downloads happen in `bdroidd`; rootd never
  has network.
- A bundle is never loaded from `$HOME` or a user-writable path.

### 10. Migration and compatibility

- `runtime.toml` and `instance.toml` carry `schema_version`; unknown versions are refused.
- There is no released-user schema migration in the pre-release line. Schema 1 is a
  development bootstrap; delete/recreate an instance or convert it with `runtime use`. Once a
  released version exists, schema changes need one-way migrations and a `.bak`.
- Patch sets are immutable provenance; rebasing upstream produces a new runtime ID, never an
  in-place patch.
- The current development `[runtime]` in `rootd.toml` remains only as a bootstrap setting for
  C1; it is removed once an installed bundle exists.

### 11. Delivery slices

| Slice | Scope | Acceptance |
|---|---|---|
| C1 | manifest, registry, `runtime list/status`, read-only | CLI lists a hand-installed bundle; broken manifest is reported, not fatal |
| C2 | admin `runtime install/remove`, hash/atomicity | tampered bundle refused; no partial dir; remove-unused |
| C3 | instance `runtime_id`/image binding, use/rollback, dev-bootstrap conversion | stopped switch, running refusal, rollback, broken binding |
| C4 | image sets and capability resolution (D) | A/B NVIDIA, C–G official, mixed per-instance image |
| C5 | desktop runtime manager and wizard | same states/actions as CLI; no silent update |

## Implementation status

C1, C2, C3 landed and live-tested on the A/B host: manifest validation, rootd admin
install/remove with `SHA256SUMS`, tamper refusal, atomic staging, referenced removal refusal,
CLI pkexec, schema 2 `runtime_id`/previous, per-instance runtime resolution and CLI
use/rollback. C4 image registry/catalog/download, local/URL install/remove, per-instance
`image_system`/view/cfg and requirement checks landed; live image `use` + create/start passed.
Install preflight landed: the bundle tree's `tools/config/__init__.py` version must match
`runtime.toml`, and `patches.json` must agree with the manifest and carry minimum feature
versions (instance-images, private-root, data-image); a second bundle with the same id is
refused unless its `SHA256SUMS` hash matches.
Setup and uninstall landed (plain uninstall live; `--purge` open).
Default preference landed: `runtime.default.set` writes `~/.config/bdroid/config.toml` after
checking the runtime is installed and healthy; creation resolves requested → default → rootd
bootstrap; `runtime list` marks the default. Read-only runtime/image listing and the
per-instance binding view moved to `bdroidd`; rootd keeps the privileged writes.
`runtime.patches` reports the manifest base, patch-set name, tree and feature versions for
an installed or cached runtime.
Remaining: mixed A/B + C–G, capability resolution, C5 desktop, `runtime.status`.
No released-user migration in the pre-release line; development schema 1 can be recreated/converted.
`rootd.toml [runtime]` remains bootstrap/default. See [`../status.md`](../status.md).

## Not in this ADR

- Applying patches in place or editing a bundle.
- Automatic proprietary blob downloads; images/runtime assets are pinned artifacts.
- Mixed A/B + C–G without per-instance image sets.
- Runtime adoption after daemon crash; lifecycle supervision is separate.

## Consequences

- A runtime becomes an installed artifact, not a path in a config file.
- The daemon can explain exactly why a mode is unavailable instead of surfacing a Waydroid
  error.
- More on-disk state; every add is hash-checked and removable only when unreferenced.
- Two families mean two build pipelines and a capability matrix; A/B and C–G are no longer
  implied by a single checkout.
