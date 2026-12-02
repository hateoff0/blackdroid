# Release procedure

One maintainer runs it end to end. Everything here is mechanical; the only judgement call is
what the release is allowed to claim, and that is already written in
[`status.md`](status.md) — release notes never claim more than that page's evidence.

## 1. Version policy

- The version lives in `[workspace.package].version` in `Cargo.toml`. `bdroid --version`, the
  artifact name and the package manifest follow it.
- `apps/desktop/src-tauri/tauri.conf.json` carries the same number for the launcher window and
  the desktop entry. Nothing checks the two against each other: **bump both in the same commit**.
- Pre-1.0: a minor bump may break the CLI, the RPC and the on-disk formats. From 1.0 the CLI
  contract, the exit codes and the on-disk `schema_version`s are the stable surface.
- A wire change always needs an ADR and a protocol bump (`hello` negotiates it; there is no
  compatibility window, so `bdroidd` and `bdroid-rootd` ship together).
- Migrations for released data formats are mandatory from the first release; before that,
  development data may be recreated ([`roadmap.md`](roadmap.md) §5).

## 2. What the artifact is

`cargo xtask package` builds the release binaries plus `bdroid-desktop` and stages
`dist/bdroid-<version>-<target>.tar.gz` plus `dist/SHA256SUMS` (the checksum of that archive,
uploaded next to it):

```text
bin/{bdroid,bdroidd,bdroid-rootd,bdroid-shell,bdroid-pointer,bdroid-desktop}
install.sh   VERSION   TARGET   LICENSE   SHA256SUMS
share/applications/{dev.bdroid.desktop.desktop,bdroid-shell.desktop}
share/icons/hicolor/<sizes>/
share/doc/install.md
```

`install.sh` verifies `SHA256SUMS` and the packaged binary version before it writes anything,
installs under `/usr`, and generates `/usr/lib/bdroid/manifest.toml` (schema 1: version, target
and the sha256 of every installed binary) from `VERSION`/`TARGET`. `cargo xtask package --skip-build` re-stages the current build.
Android image sets are not release assets. Runtime bundles are published from the separate
[`blackdroid-runtimes`](https://github.com/hateoff0/blackdroid-runtimes) repository under
`runtime-<version>` tags; `bdroid` reads that repository's latest `runtimes.toml` by default,
and `--base-url` selects a mirror or a local tree.

## 3. Before tagging

1. `docs/status.md`: bump the snapshot date and make sure every claim in the release notes is
   marked live there. Fixture-only stays fixture-only.
2. `CHANGELOG.md`: rename `Unreleased` to `## <version> — <YYYY-MM-DD>` and open a fresh
   `Unreleased`.
3. Bump `Cargo.toml` and `apps/desktop/src-tauri/tauri.conf.json`; refresh `Cargo.lock`
   (`cargo update --workspace`).
4. `cargo xtask ci` — includes `docs --check` and `types --check`, so a stale generated page or
   TS binding fails the release here rather than in the artifact.
5. `cargo xtask package`.
6. Smoke-test the artifact on a clean host, not the build host:
   `./install.sh --check`, `./install.sh`, `bdroid --version`, `bdroid setup --check`,
   `bdroid setup` (which downloads the GPU-matched runtime), `bdroid runtime list --installed`,
   `bdroid doctor`, then `bdroid create` + `bdroid start` once. Open Settings → Updates in
   `bdroid-desktop` and confirm the catalog report renders.
7. **Update cell:** install the previous release on the same host, then run this artifact (or
   the one-line `--from-release`). Confirm the installer prints old → new, setup re-applies
   units with `--force`, the guest data and images survive, and `bdroid update check` reports
   the separate runtime/image builds. A daemon-only install must stay launcher-free.
8. `bdroid uninstall` on that host to prove removal still works from this artifact.

Steps 6–7 are the ones that catch real regressions; do not skip them because CI is green.

## 4. Publish

The release page body is a curated document, not a CHANGELOG dump: compose
`blackdroid-release-v<version>.md` next to the checkout — the pitch, the one-line installer,
highlights proven by `status.md`, the asset table with full SHA-256, honest limits, license —
and link the CHANGELOG from it.

1. Make the repository public **before** anything else: `install.sh --from-release` and the
   README one-liner need anonymous access.
2. Run `cargo xtask package` once, after every release commit is in: the archive embeds file
   mtimes and is not reproducible yet, so the build on the release commit is the asset whose
   hash goes into the body file. Rebuilding afterwards changes the hash.
3. `git tag -a v<version> -m "blackdroid v<version>"` (`-s` once a signing key exists).
4. `git push origin main v<version>`.
5. Create the release:

   ```sh
   gh release create v<version> --title "blackdroid v<version>" \
     --notes-file ../blackdroid-release-v<version>.md \
     dist/bdroid-<version>-<target>.tar.gz dist/SHA256SUMS --latest
   ```

   Latest, never prerelease or draft: `--from-release` resolves the newest `v*` and would
   install a prerelease.

6. Verify anonymously before announcing: fetch the README one-liner through `--check` and
   download both assets from a shell without credentials, `sha256sum -c SHA256SUMS`.

Only attach files produced by step 2 on the tagged commit. Never overwrite an asset after
publish: `install.sh` pins the packaged binary version, so retarget users by publishing a new
patch version instead.

## 5. Runtime release

Runtime bundles have their own version and never use a `v*` tag, so `install.sh --from-release`
cannot mistake one for a package:

1. Build the `mesa` and `nvidia` bundles from the tagged patch set.
2. Write `runtimes.toml` and `SHA256SUMS` next to the two archives.
3. Publish them as `runtime-<version>` in `blackdroid-runtimes`:
   - `blackdroid-mesa-<version>.tar.gz`
   - `blackdroid-nvidia-<version>.tar.gz`
   - `runtimes.toml`
   - `SHA256SUMS`
4. Smoke-test on a clean install: `bdroid runtime list --available`,
   `bdroid runtime download <id>`, `bdroid runtime install <id>`.

The catalog is not signed; transport is HTTPS and integrity is SHA-256. The archive hash is
`archive_sha256` in the catalog; the inner `SHA256SUMS` is `bundle_sha256`. Never overwrite a
published runtime asset; publish a new `runtime-<version>`.

## 6. After publishing

- Add the new row to `SECURITY.md`'s supported-versions table if the policy changed.
- Close the milestone and move whatever slipped into the next one in
  [`roadmap.md`](roadmap.md) §4.
- Check that `README.md` and `README.ru.md` still describe the shipped state: both point at
  `/releases/latest`, so the link needs no edit — the text around it does.
