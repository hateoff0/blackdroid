# Roadmap and acceptance

> Ordered by dependency. Current state: [`status.md`](status.md). Detailed designs:
> [`plan/`](plan/README.md). Target contract: [`architecture.md`](architecture.md). Runtime
> decisions: [ADR-0021](adr/0021-runtime-and-patch-manager.md).

## 1. Scope and order

The product becomes useful in this order:

1. a validated runtime and image set;
2. a real instance that boots;
3. ADB and ARM translation on that instance;
4. a clean-machine setup;
5. a shell/desktop over a working instance.

Shell/desktop, C–G modes and mixed A/B + C–G never block the A/B daemon and CLI. A/B is the
first end-to-end product path; stock/Mesa is the second.

```
C1 runtime registry ─ done
C2 runtime install/remove ─ next
C3 instance runtime binding/use/rollback
C4 image sets + capability resolution
D  C–G modes / host assets
E  setup, install, uninstall
F  real CLI acceptance + soak
G  shell, desktop, keymaps
```

## 2. Done

| Phase | Output | Evidence |
|---|---|---|
| A | daemon/rootd/CLI lifecycle, boot wait, live state, lease IP, ADB start/connect/install/uninstall/shell | fake runtime/LXC/ADB CLI acceptance; `cargo xtask ci` |
| B | default `none`; on-demand libndk/libhoudini download or local bundle; rootd apply/remove; props; `abilist` verify | rootd apply/remove test, ADB verify CLI smoke; real guest pending |
| C1 | runtime manifest + registry + `runtime list` | rootd manifest tests, CLI smoke |
| C2 admin | rootd one-shot `runtime.install/remove`; SHA256SUMS, tamper/staging/reference tests; CLI pkexec wrapper | rootd tests; CLI wrapper compiles; host preflight still next |
| C3 binding | schema 2 `runtime_id`/previous; rootd runtime use/rollback; per-instance runtime for container/session; CLI use/rollback; legacy previous derivation | CLI smoke a → b → rollback; default runtime/full migration pending |

“Evidence” here is repository-local; live hardware evidence is an explicit gate in F.

## 3. Phases

### C2 — runtime install and remove

**Status:** rootd admin path implemented: manifest/`SHA256SUMS` validation, tamper refusal,
atomic staging, referenced removal refusal; tests in `bdroid-rootd`. Still next: `pkexec`/CLI
install UX and `waydroid --version`/patch-marker host checks.

**Goal.** Turn a release asset into an immutable installed bundle, or refuse it without
leaving a partial directory.

Work remaining:

- release asset wrapper (directory is supported; tar.zst optional);
- admin `pkexec`/CLI surface and progress;
- host checks (`waydroid --version`, patch markers, mode prerequisites);
- duplicate same-ID/different-hash policy test;
- removal of the last/default runtime policy.

Acceptance as before: valid install listed; one tampered byte refused with no staging debt;
referenced removal refused; unreferenced removal gone.

Depends on: C1. Risks: bundle format churn, Python entry resolution, rootd security review.

### C3 — per-instance runtime binding, use, rollback

**Status:** runtime binding/use/rollback implemented in rootd and CLI; schema 2 supports
`runtime_id`/`previous_runtime_id`; rootd resolves a per-instance bundle for container/session.
Still pending: default-runtime preference, image IDs (C4), and running-switch negative tests.
There is no released-user migration: 0.0.0 has no users. Schema 1 is the development bootstrap;
a developer may delete/recreate it rather than migrate every instance.

**Goal.** A runtime is a property of an instance, not of the daemon process.

Work:

- `instance.toml` schema 2: `runtime_id`, `image_system`, `image_vendor`; remove absolute
  `[runtime]` from the happy path;
- development bootstrap: schema 1 path that resolves under `runtimes/<id>` can be converted
  by `runtime use`; no released-user migration is promised at 0.0.0;
- resolver in `bdroid-core`: requested → default → host recommendation; family/mode/image
  validation before rootd;
- `instance.prepare` and `container.start` read the binding, set `WAYDOID_ROOT`, and never use
  a global development runtime when a bundle exists;
- `runtime use <instance> <id>` and `runtime rollback <instance>` only while stopped; record
  previous binding; running refusal is `E_STATE`;
- `runtime.default.set` in user config (no root); `runtime list` shows default/usage.

Acceptance:

- new instance with runtime A; stop → switch to B → start; rollback A;
- running switch refused, state unchanged;
- unknown runtime/image → Broken, not repaired;
- dev-bootstrap conversion and rollback evidence (not a released-user migration).

Depends on: C2. Risks: rootd/daemon ownership of instance state. Remaining acceptance:
running-switch refusal, default selection, live image-binding validation.

### C4 — image sets and capability resolution

**Status:** official OTA catalog/list (`image list`), official system+vendor download
(`image download --android-version --variant`), local/URL install, remove, per-instance binding
(`image use`, `.bdroid-images` view, cfg `images_path`), runtime-requirement and start-time
checks implemented. Download is HTTPS/file via `curl` with hash/size verification and resume.
Still pending: disk preflight, older-build selection, full capability resolution, live
Waydroid validation, mixed A/B + C–G.

**Goal.** Pick the right system/vendor pair per instance, so modes stop sharing one vendor
image.

Work:

- `image.toml`: id, channel, android version, variant, system/vendor hashes, size, source,
  provenance; image store under `/var/lib/bdroid/images/<id>/`;
- official and NVIDIA vendor channels; `system` may be shared, `vendor` per mode;
- per-instance `image_system`/`image_vendor`; `runtime.toml.images` requirements checked
  before binding and before start;
- A/B → NVIDIA vendor; C–G → official; M → official; mixed per-instance path for A/B + C–G;
- official OTA metadata (`https://ota.waydro.id`), system/vendor zip verification and assembly;
- downloader in `bdroidd` (HTTPS/file, resume, size limit, sha256), admin `image.install`;
- disk-space preflight; remove unused image; broken image binding in `ls`.

Acceptance:

- A/B and G on one farm with distinct vendor images;
- missing/wrong image → `E_PRECONDITION` + remedy; no substitution;
- tampered image refused; disk checks; unused remove.

Depends on: C3. Risks: image size/download, live `images_path` integration, NVIDIA
vendor image provenance.

### D — C–G GPU modes

**Goal.** Make C–G first-class where the host has the assets.

Work:

- C/D: source NVK + Rust RM root (`dev/source-native`, `wd-native activate`);
- E/F: glibc-shim root (`dev/native-deploy`);
- G: official vendor + `wd-venus` socket;
- product capability checks for each root/image/service; mode in runtime manifest;
- matrix same-mode pairs and C–G mixed; do not add mode branches to the multi-instance patch;
- C–F are developer modes; product labels them as such; G is user-facing.

Acceptance: one C, D, E, F, G instance; C–G mixed on official image; A/B not mixed until C4;
every refusal names the missing asset.

Depends on: C4/D host assets. Risks: proprietary staging, builds, venus socket sharing.

### E — setup, install, uninstall

**Status:** first-run implemented: `bdroid setup` writes the uid allowlist, `/var/lib/bdroid`
dirs and systemd units, enables `bdroid-rootd`; `bdroid uninstall [--purge]` removes owned
units/allowlist and preserves data unless purged; `doctor` checks deps, daemon/rootd, allowlist,
dirs and units. Pending: packaged binaries/`install.sh`, firewall/GPU/udev, automatic user-unit
activation.

**Goal.** Clean machine → `bdroid setup` → runtime/image → create/start/session/ADB, and a
removal that leaves no units/socket/policy.

Work:

- `bdroid setup` → `pkexec bdroid-rootd admin setup`: uid allowlist, `/etc/bdroid/rootd.toml`,
  systemd units `bdroidd` (user) and `bdroid-rootd` (system), runtime dir, LXC/binder checks,
  UFW/nft input 53/67/68 + route in/out, udev for NVIDIA/udmabuf, image/runtime prerequisites;
- `install.sh`/package layout, `bdroid uninstall`, `bdroid doctor` per prerequisite;
- idempotent setup; visible admin confirmation; rollback on partial failure; no silent root;
- remove only owned rules/units/files; preserve user data unless asked.

Acceptance: clean host → setup → create/start/ADB; repeat setup safe; uninstall leaves no
units/socket/policy; UFW/nft host verified.

Depends on: C2–C4. Risks: distro-specific packaging, firewall backends, security review.

### F — real CLI acceptance

Run the product, not fixtures:

1. `cargo xtask ci`;
2. `bdroid doctor`, `setup`, runtime/image install;
3. create/start/session on a real Waydroid runtime;
4. ADB connect/install/uninstall/shell;
5. translator install/verify with an ARM-only APK; remove;
6. two instances: ports/IPs, GPU/VRAM, stop-one;
7. 20-cycle soak with counters; evidence directory;
8. uninstall cleanup.

Acceptance: every command exits 0; negative cases return stable kinds/remedies; evidence is
real hardware, not fake.

### G — shell and desktop

- `bdroid-shell`: Smithay, fixed Android resolution, `stretch|fit|native`, F11, keymap
  overlays (ADR-0004);
- Tauri launcher/sidebar/overlay: runtime manager cards, wizard, instance details, error
  remedies (ADR-0005);
- shell/desktop consume the API; they do not own state.

## 4. Release milestones

| Milestone | Must have | Explicitly not required |
|---|---|---|
| 0.1 A/B | setup, runtime C2/C3, image C4, create/start/session, ADB, translators on NVIDIA A/B | C–G, mixed, shell, desktop |
| 0.2 stock | stock-multi + Mesa on AMD/Intel; image catalog | C–G |
| 0.3 modes | G, then C–F where assets exist; per-instance vendor images/mixed | shell polish |
| 0.4 shell | Smithay window and keymaps | desktop |
| 1.0 | desktop, install/uninstall polish, soak/doc gates | out-of-scope features |

## 5. Cross-cutting gates

Every phase:

- schema changes carry `schema_version`; released-version migrations are required only once a
  released version exists; 0.0.0 development data may be recreated;
- no new source of truth; protocol DTOs in `bdroid-proto`, schemas documented;
- `cargo xtask ci` green; budgets respected; one runnable check per non-trivial branch;
- rootd changes need explicit security review: allowlist, path confinement, no network,
  closed operation set;
- docs updated: `status.md` (live/fake), `roadmap.md`, plan doc, ADR if contract changes;
- no personal data in commits.

## 6. Risks

| Risk | Mitigation |
|---|---|
| rootd security drift while growing lifecycle | closed operations, admin only for new bytes, review each PR |
| two runtime families diverge | manifests/capabilities; CI builds both; no mode branches in the patch |
| image downloads/provenance | pinned hashes, size limits, admin install; no silent source |
| fake tests become the only proof | F gate: real hardware acceptance and evidence |
| per-instance vendor image complexity | C4 first; no mixed claim before it |
| shell scope creep | G after F; shell consumes API only |
