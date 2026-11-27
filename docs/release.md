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
   `bdroid doctor`, then `bdroid create` + `bdroid start` once.
7. `bdroid uninstall` on that host to prove removal still works from this artifact.

Step 6 is the one that catches real regressions; do not skip it because CI is green.

## 4. Publish

```sh
git tag -s v<version> -m "blackdroid v<version>"
git push origin main v<version>
```

Then create the GitHub Release for that tag:

- title `blackdroid v<version>`;
- body: that version's `CHANGELOG.md` section, plus the honest-limits line from the README and a
  link to [`install.md`](install.md);
- assets: `bdroid-<version>-<target>.tar.gz` and its `SHA256SUMS` (a separate file so
  `sha256sum -c SHA256SUMS` works on the download);
- check *Set as the latest release*.

Only attach files produced by step 5 on the tagged commit. Never overwrite an asset after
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
