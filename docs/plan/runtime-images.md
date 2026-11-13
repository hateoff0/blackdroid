# Runtime and image plan

This refines ADR-0021. The ADR is the decision; this page is the implementation plan.

## Runtime bundle

```
<bundle>/
  runtime.toml
  SHA256SUMS
  waydroid/…            # entry + Python tree, no symlinks
```

`runtime.toml` schema 1:

```toml
schema_version = 1
id = "nvidia-multi-1.6.3-mi27"
family = "nvidia"                 # stock | nvidia
waydroid_version = "1.6.3"
base = "a33a5c0…"
entry = "waydroid/waydroid.py"
python = "/usr/bin/python3"
bundle_sha256 = "…"               # sha256 of SHA256SUMS
capabilities = ["multi-instance", "nvidia-prolapse"]
modes = ["A", "B", …]
images = { system = "official-a13", vendor = "nvidia-a13|official-a13" }

[patch_set]
name = "s1-on-wdn-v3"
patches = 27
tree = "cec29ae…"
sha256 = "…"
features = ["instance-cli", "…"]   # optional; stable IDs the set declares

[wdn]                             # nvidia only
version = "0.2.0"
precondition_sha256 = "…"
```

`bundle_sha256` is the hash of `SHA256SUMS`; `SHA256SUMS` covers every payload file except
itself and `runtime.toml`. The manifest is the trusted description (release signature), not
self-hashed; including `runtime.toml` in the sums would make `bundle_sha256` circular. No
symlinks, no `..`, no absolute paths. The installer checks ownership and size limits.

## Install (C2)

1. admin one-shot `bdroid-rootd admin runtime.install <bundle>` (no socket path);
2. parse manifest and validate family/modes/WDN/entry;
3. verify `SHA256SUMS`, bundle hash, every file, entry presence; require the tree's
   `tools/config/__init__.py` version to equal `waydroid_version` and the `instance-images`
   and `private-root` features (or their tree markers, for bundles without a feature list);
4. copy to `runtimes/.staging/<id>-<pid>`, fsync, atomic rename to `runtimes/<id>`;
5. same id + same hash → `E_EXISTS`; same id + other hash → refused; failure removes staging.

Remove: refuse if any instance references the runtime; rootd refuses the last installed
runtime, and the CLI refuses the user default before pkexec; remove only after a stopped-state
check and ownership check.

## Binding (C3)

Instance records `runtime_id`; resolution is requested → default → host recommendation.
Implemented and live-tested: rootd per-instance resolution, `runtime use/rollback`, previous
ID. Default is implemented: `runtime default <id>` validates against the rootd list and writes
`runtime_default` to `~/.config/bdroid/config.toml`; creation binds it, `--runtime` overrides,
and a missing/broken default is a loud `E_PRECONDITION` rather than a silent fallback.
No released-user migration: pre-release development schema 1 can be recreated or converted with
`runtime use`.
Family/mode/image validation happens before rootd. Switching requires stopped; previous
binding is recorded for rollback. No `current` symlink.

## Image sets (C4)

```
images/<id>/
  image.toml       # id, android, variant, channel, hashes, sizes, provenance
  system.img
  vendor.img
```

- System image may be shared across instances; vendor image is per mode:
  - A/B: NVIDIA vendor image;
  - C–G: official vendor image;
  - M: official.
- Per-instance `image_system`/`image_vendor`; mixed A/B + C–G uses separate vendor images.
  Implemented: binding creates a symlink view and cfg `images_path`; runtime `[images]`
  requirements are checked on bind and start; missing view/files fail with a remedy.
- Implemented: `image.toml` registry, `bdroid image list`, and local admin
  `image.install/remove` (hash/size, atomic staging, in-use refusal).
- Official OTA catalog: `https://ota.waydro.id/{system,vendor}`, system zip from
  `system/lineage/waydroid_<arch>/<VANILLA|GAPPS>.json`, vendor zip from
  `vendor/waydroid_<arch>/<MAINLINE|HALIUM>.json`; verify zip + assembled image hashes.
- Disk preflight: local `image.install` checks the actual `system.img`/`vendor.img` sizes on
  the images filesystem; daemon downloads check manifest/archive sizes on the cache filesystem.
- CLI `image list` shows the official catalog and installed state; `image download
  --android-version 13 --variant gapps` downloads and installs; `--url` installs any zip.
- Private downloader: `https://`/`file://`, a stable partial cache with `curl` resume, size
  limit and sha256; `--base-url` selects an `https://` mirror or a local `file://` OTA tree,
  and `image install <bundle>` is the fully offline path. Older-build selection is pending.
  Rootd never has network.
- Remove unused image; in-use/runtime-required images are refused. The current live host has
  one image bundle, so mixed A/B + C–G acceptance is not represented.

## Capability resolution

```
requested mode + family + host GPU
  → runtime family (stock/nvidia)
  → modes contains mode
  → image set satisfies runtime.images
  → WDN roots / venus / dev-root / native-deploy present
  → start
```

Every missing item is `E_PRECONDITION` with a concrete remedy. No fallback from NVIDIA to
software, no A/B vendor image for C–G, no silent image substitution.

## C–G (D)

- C/D: source NVK + Rust RM staged root; official vendor image.
- E/F: glibc-shim staged root; official vendor image.
- G: official vendor + venus socket; host `wd-venus`.
- C–F are developer modes; G is user-facing.
- Matrix same-mode pairs first; mixed C–G only with one official image; A/B mixed after C4.
- Multi-instance patch stays mode-agnostic.

## Release/build plan

- Build `stock-multi` and `nvidia-multi` from pinned bases and patch sets; produce manifest and
  `SHA256SUMS`; CI verifies tree and loads `waydroid --version`.
- Bundles are release assets; runtime install is admin-only; no in-place patch.
- Upstream rebase produces a new runtime id; rebase checks are CI gates.
- Build provenance and size limits are recorded; no untrusted source at runtime.
