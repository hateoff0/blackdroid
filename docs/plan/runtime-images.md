# Runtime and image plan

This refines ADR-0021. The ADR is the decision; this page is the implementation plan.

## Runtime bundle

```
<bundle>/
  runtime.toml
  SHA256SUMS
  waydroid/…            # entry + Python tree, no symlinks
  waydroid/patches.json # set, tree, waydroid_version, features
```

`runtime.toml` schema 2:

```toml
schema_version = 2
id = "blackdroid-nvidia-0.0.0"
family = "nvidia"                 # mesa | nvidia
waydroid_version = "1.6.3"
base = "a33a5c0…"
entry = "waydroid/waydroid.py"
python = "/usr/bin/python3"
bundle_sha256 = "…"               # sha256 of SHA256SUMS
capabilities = ["multi-instance", "nvidia-prolapse"]
modes = ["nvidia-prolapse", "nvidia-prolapse+native-gl", "glibc-shim", "venus"]
images = { system = "official-a13", vendor = "nvidia-a13|official-a13" }

[patch_set]
name = "blackdroid-patches-0.0.0"
tree = "3e15dde…"                  # content identity
features = { "instance-cli" = 1, "data-image" = 2, … }

[wdn]                             # nvidia only
version = "0.2.0"
precondition_sha256 = "…"
```

`bundle_sha256` is the hash of `SHA256SUMS`; `SHA256SUMS` covers every payload file except
itself and `runtime.toml`. The manifest is the trusted description (release signature), not
self-hashed; including `runtime.toml` in the sums would make `bundle_sha256` circular. No
symlinks, no `..`, no absolute paths. The installer checks ownership and size limits.

`modes` uses the product renderer names. Installed bundles may still carry the harness
letters (`A`/`B` → `nvidia-prolapse`, `E`/`F` → `glibc-shim`, `G` → `venus`, `M` → `mesa`);
the daemon translates them in `runtime list`. C/D (source NVK) is harness-only and is not
shown by the product.

## Install (C2)

1. admin one-shot `bdroid-rootd admin runtime.install <bundle>` (no socket path);
2. parse manifest and validate family/modes/WDN/entry;
3. verify `SHA256SUMS`, bundle hash, every file, entry presence; require the tree's
   `tools/config/__init__.py` version to equal `waydroid_version`, `patches.json` to agree
   with the manifest, and `instance-images >= 1`, `private-root >= 1`, `data-image >= 2`;
4. copy to `runtimes/.staging/<id>-<pid>`, fsync, atomic rename to `runtimes/<id>`;
5. same id + same hash → `E_EXISTS`; same id + other hash → refused; failure removes staging.

Remove: refuse if any instance references the runtime; rootd refuses the last installed
runtime, and the CLI refuses the user default before pkexec; remove only after a stopped-state
check and ownership check.

### Catalog and download (implemented)

`runtimes.toml` schema 1 on a release base (`https://` mirror or a `file://` tree) lists the
bundles. Without `--base-url`, `BDROID_CATALOG_DIR` names a local tree, then the base from the
last catalog fetch is reused, and finally the public
`blackdroid-runtimes/releases/latest/download` catalog is used:

```toml
schema_version = 1

[[runtimes]]
id = "blackdroid-nvidia-0.1.0"
family = "nvidia"
waydroid_version = "1.6.3"
features = { "instance-images" = 1, "data-image" = 2, … }
tree = "3e15dde…"
modes = ["nvidia-prolapse", "nvidia-prolapse+native-gl"]
size = 12345678                    # archive bytes
bundle_sha256 = "…"                 # sha256 of the bundle's SHA256SUMS
archive = "blackdroid-nvidia-0.1.0.tar.gz"   # relative to the base
archive_sha256 = "…"                # sha256 of the archive
```

The file-by-file form is still accepted: `url` points at a directory holding `runtime.toml` and
`SHA256SUMS`, and the per-file sums are checked as they arrive. An archive entry downloads one
`.tar.gz` into `.partial/<id>.tar.gz`, checks `archive_sha256`, lists the tar for absolute
paths, `..`, symlinks, hardlinks and other special entries, caps the unpacked size, extracts
into `.partial/<id>`, then checks the manifest against the catalog, `SHA256SUMS` against
`bundle_sha256`, and every file against its sum. The verified tree is renamed atomically into
`cache/runtimes/<id>`. Rootd never downloads. `runtime list` merges installed, cached and
catalog rows (`--available`, `--installed`, `--refresh`), and `runtime install <id>` hands the
verified cache directory to the same admin installer as a local path.

`bdroid setup` uses that path on a normal first run: it selects the family with the same policy
as `--gpu-mode auto` (NVIDIA render node → `nvidia`, otherwise `mesa`), downloads the newest
catalog entry for the family, installs it through rootd and writes the default. `--no-runtime`
skips the step, `--runtime-family mesa|nvidia` overrides the detection and `--runtime <id>`
picks an exact catalog entry. A catalog or network failure does not roll back host setup.

### Published source (release contract)

Each runtime release also publishes the source patch set behind the bundles:

- `blackdroid-patches-<release>.tar.gz` — precondition, ordered series, squashed patch,
  `set.toml`, `bundle.toml`, rebuild script and documentation;
- `blackdroid-patches-<release>.patch` — the squashed patch alone.

The canonical copy is `blackdroid-runtimes/patches/<release>/`; the release-level
`SHA256SUMS` covers the source archive. The catalog does not reference the source assets and
`bdroid` never downloads them during install. `rebuild.sh` must reproduce the same `tree` that
the catalog and `patches.json` record; the bundles stay byte-identical when only the source
assets are added. The bundle layout, manifest fields and hash rules are in
`blackdroid-runtimes/docs/bundle-format.md`; `scripts/build-bundle.py` rebuilds both families
from the verified tree and fails if `bundle.toml`'s recorded `bundle_sha256` does not
reproduce. The policy is in `blackdroid-runtimes/docs/patch-policy.md`.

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

- System image may be shared across instances; vendor image is per renderer:
  - `nvidia-prolapse`: NVIDIA vendor image;
  - `glibc-shim`, `venus`, `mesa`: official vendor image.
- Per-instance `image_system`/`image_vendor`; mixed renderer roots use separate vendor images.
  Implemented: binding creates a symlink view and cfg `images_path`; runtime `[images]`
  requirements are checked on bind and start; missing view/files fail with a remedy.
- Implemented: `image.toml` registry, `bdroid image list`, and local admin
  `image.install/remove` (hash/size, atomic staging, in-use refusal).
- Official OTA catalog: `https://ota.waydro.id/{system,vendor}`, system zip from
  `system/lineage/waydroid_<arch>/<VANILLA|GAPPS>.json`, vendor zip from
  `vendor/waydroid_<arch>/<MAINLINE|HALIUM>.json`; verify zip + assembled image hashes.
- Disk preflight: local `image.install` checks the actual `system.img`/`vendor.img` sizes on
  the images filesystem; daemon downloads check manifest/archive sizes on the cache filesystem.
- CLI `image list` merges cached and installed rows plus the official catalog;
  `image download --android-version 13 --variant gapps` only fills
  `cache/images/<id>`, and `image install <id>` is the separate admin step. `--url` installs
  any zip; a cached id installs without the daemon.
- Private downloader: `https://`/`file://`, a stable partial cache with `curl` resume, size
  limit and sha256; `--base-url` selects an `https://` mirror or a local `file://` OTA tree,
  and `image install <bundle>` is the fully offline path. Older-build selection is pending.
  Rootd never has network.
- Remove unused image; in-use/runtime-required images are refused. The current live host has
  one image bundle, so mixed renderer acceptance is not represented.

## Capability resolution

```
requested renderer + family + host GPU
  → runtime family (stock/nvidia)
  → runtime modes contain the renderer
  → image set satisfies runtime.images
  → WDN roots / venus / glibc-shim present
  → start
```

Every missing item is `E_PRECONDITION` with a concrete remedy. No fallback from NVIDIA to
software, no NVIDIA vendor image for `glibc-shim`/`venus`, no silent image substitution.

## GPU renderers (D)

- `nvidia-prolapse`: NVIDIA vendor image, ANGLE or the driver's native GL.
- `glibc-shim`: glibc-shim staged root, ANGLE or the native GL front; official vendor image.
- `venus`: official vendor + venus socket; host `wd-venus`.
- `mesa`: mesa runtime + official image.
- C/D (source NVK + Rust RM) are harness-only and are not product renderers.
- Matrix same-renderer pairs first; mixed renderers only with one official image;
  vendor-image variants after C4.
- Multi-instance patch stays renderer-agnostic.

## Release/build plan

- Build `blackdroid-mesa` and `blackdroid-nvidia` bundles from pinned bases and patch sets;
  produce manifest and `SHA256SUMS`; CI verifies tree and loads `waydroid --version`.
- Bundles are release assets in `blackdroid-runtimes` under `runtime-<version>`; each release
  carries both family archives, `runtimes.toml` and `SHA256SUMS`. Runtime install is
  admin-only; no in-place patch.
- Upstream rebase produces a new runtime id; rebase checks are CI gates.
- Build provenance and size limits are recorded; no untrusted source at runtime.
