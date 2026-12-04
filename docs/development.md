# Development

## Toolchain

- `rustup` with `rust-toolchain.toml` (pinned; MSRV = stable − 2).
- `cargo install cargo-deny` — `cargo xtask ci` runs license/advisory checks with it.
- `bun` — the launcher (`apps/desktop`) and its typecheck/tests run in CI.
- `libxkbcommon` development headers — `bdroid-shell` links the system library. Debian/Ubuntu:
  `libxkbcommon-dev`; Arch: `libxkbcommon`; Fedora: `libxkbcommon-devel`.
- Runtime tools for live work: LXC, binder kernel support, `adb`, `curl`, `unzip`/`md5sum`
  (translators), and for NVIDIA modes the WDN host stack.
- A clean-host install is in [`install.md`](install.md); `bdroid setup` configures the product,
  it does not install these packages.

## Commands

| Command | What it does |
|---|---|
| `cargo xtask ci` | fmt --check · clippy `-D warnings` · tests · cargo-deny · loc · deps · docs --check · types --check |
| `cargo xtask loc` | LOC table vs per-crate budgets; >150 % fails, files >500 lines warn |
| `cargo xtask deps` | transitive dep counts vs budgets |
| `cargo xtask docs` | write `docs/cli.md` from `bdroid schema`, `docs/protocol.md` from the dispatch tables and `docs/data-formats.md` from the format schemas; `--check` fails when any is stale |
| `cargo xtask types` | write `apps/desktop/src/api/generated/` from `bdroid-proto`; `--check` fails when it is stale |
| `cargo xtask package` | release binaries + `bdroid-desktop`, staged as `dist/bdroid-<version>-<target>.tar.gz` with `install.sh` and `SHA256SUMS`; `--skip-build` re-stages the current build ([`release.md`](release.md)) |
| `cargo xtask integ` | leak gate: baseline vs current counter snapshot |
| `cargo xtask commit-lint --title …` | Conventional Commits, closed type/scope lists |
| `cargo xtask hooks install` | `core.hooksPath=.githooks` |

`cargo xtask ci` is the same gate as GitHub Actions. Do not push with a red gate.

### Launcher MCP (development)

`cd apps/desktop && bun run dev:mcp` builds the launcher with the optional
`tauri-plugin-mcp-bridge` and merges `src-tauri/tauri.mcp.conf.json`, which adds the
`mcp-bridge:default` capability and `withGlobalTauri`; the bridge binds to `127.0.0.1`
(WebSocket from port 9223). Point an MCP client at `bunx @hypothesi/tauri-mcp-server` to
screenshot the webview, inspect the DOM, or call the generic `rpc` command:
`webview-execute-js --script '(async () => await window.__TAURI__.core.invoke("rpc",
{ method: "daemon.status", params: null }))()'`. The `mcp` feature and the extra
capability are off by default and must stay out of release builds; it is a development
aid, not part of the product contract.

## LOC and dependency budgets

`cargo xtask loc` counts **production** `*.rs` lines per crate: `#[cfg(test)]` items and the
files a `#[cfg(test)] mod name;` declaration reaches are excluded (ADR-0022, ADR-0049). CI
fails only above **150 %** of a crate budget. Raw files over **500
lines** are soft warnings. `cargo xtask deps` counts transitive dependencies and also fails
above 150 %. Raising a budget requires an ADR.

Current (`2026-12-03`; rebased by ADR-0049; re-run `cargo xtask loc` before refreshing this
table):

| Crate | LOC | Budget | Used | Status |
|---|---:|---:|---:|---|
| bdroid-proto | 1474 | 1700 | 86% | TS derives (ADR-0041, rebased by ADR-0049) |
| bdroid-core | 5965 | 4800 | 124% | rebased by ADR-0049 |
| bdroid-client | 951 | 1000 | 95% | rebased by ADR-0049 (was ADR-0044) |
| bdroidd | 7697 | 7600 | 101% | rebased by ADR-0049 (was ADR-0043) |
| bdroid-rootd | 5626 | 5500 | 102% | rebased by ADR-0049 |
| bdroid-cli | 9776 | 6600 | 148% | rebased by ADR-0049 (was ADR-0039) |
| bdroid-panel | 3530 | 3600 | 98% | keymap editor, HUD and sidebar (ADR-0050) |
| bdroid-shell | 6351 | 6600 | 96% | rebased by ADR-0049; editor/HUD glue (ADR-0050) |
| bdroid-pointer | 357 | 1200 | 29% | ok |
| src-tauri | 1046 | 1100 | 95% | launcher bridge; tray (ADR-0051); budget raised by ADR-0052 |
| xtask | 1312 | 1500 | 87% | rebased by ADR-0049 (was ADR-0040) |

Dependencies are within budget: proto 11, core 25/40, client 12/30, daemon 34/120,
rootd 34/60, cli 55/100, pointer 40/50, xtask 5; panel 45, shell 152 and src-tauri 286 have no
dep budget. The optional `ts` feature adds `ts-rs` only to the
binding generator, not to default builds. Do not raise a budget silently (ADR-0022). Pure on-disk
helpers live in
`bdroid-core` (`preflight_runtime`, `legacy_runtime_id`, `ensure_not_last_runtime`,
`instance_bridge`, `ensure_disk_space`, `guest_cfg`, `firewall` rule specs, `dbus_policy`);
read-only runtime/image listing and the per-instance binding view live in `bdroidd`, so rootd
keeps only privileged operations. `bdroid-rootd` is split into per-area modules (`instance`, `lifecycle`,
`network`, `images`, `runtime`, `translator`, `install`, `admin`, `setup`): add root operations
to the matching module, keep every file under 500 lines. `bdroidd` (`ipc`, `instance`, `images`,
`adb`, `translator`, `runtime`, `server`), `bdroid-core` (`paths`, `instance`, `runtime`,
`image`, `config`, `guest_cfg`, `firewall`, `error`) and `bdroid-cli` (`doctor`, `instance`, `adb`, `admin`, `images`, `runtime`,
`translator`) follow the same layout.

## Workspace

```
crates/bdroid-proto    JSON-RPC DTOs, error kinds, instance/runtime schema (no I/O, ts-rs)
crates/bdroid-core     paths, names, instance registry, runtime manifest validation
crates/bdroid-client   sync NDJSON client over UDS
crates/bdroidd         user daemon: state, ADB, translator download, runtime list
crates/bdroid-rootd    root service: allowlist, setup, lifecycle, static IP, ADB key,
                       translator, runtime/image admin, DBus policy
crates/bdroid-cli      `bdroid` thin CLI
crates/bdroid-panel    egui sidebar drawn over the guest frame (no windowing of its own)
crates/bdroid-shell    Smithay compositor, keymaps, hosts the panel
crates/bdroid-pointer  root-side pointer-FIFO broker
apps/desktop           Vue 3 launcher + Tauri bridge (src-tauri) + generated API bindings
xtask/                 std-only dev tasks
docs/                  contract, status, roadmap, ADRs, this guide
```

`bdroid-shell`, `bdroid-panel` and `apps/desktop` are live and ship in the packaged artifact.
Mixed renderer roots are the open item; see [`roadmap.md`](roadmap.md), the actual state is
[`status.md`](status.md).

## Build and run (development)

```sh
cargo build -p bdroid-rootd -p bdroidd -p bdroid-cli

cat >/tmp/rootd.toml <<'TOML'
[access]
uids = [1000]                 # your uid; rootd authorizes SO_PEERCRED

[runtime]
python = "/usr/bin/python3"
waydroid = "/var/lib/bdroid/runtimes/current/waydroid.py"
images = "/var/lib/bdroid/images"
TOML

# as root (or a dev user with a private --home tree)
sudo ./target/debug/bdroid-rootd --config /tmp/rootd.toml
./target/debug/bdroidd &
./target/debug/bdroid doctor
./target/debug/bdroid create gaming --scale fit
./target/debug/bdroid container start gaming
./target/debug/bdroid session gaming
./target/debug/bdroid adb connect gaming
./target/debug/bdroid ls
./target/debug/bdroid stop gaming
```

Rootd uses `/var/lib/bdroid` by default. For a disposable tree use `--home`, `--runtimes-dir`,
`--socket`; the daemon has `--home`, `--root-home`, `--lease-dir`, `--adb`, `--socket`,
`--rootd-socket`. These flags exist for tests and development; the production setup will use
fixed paths and units (`E`).

Runtime/image bundles and per-instance bindings exist. The `[runtime]` block in
`rootd.toml` remains a bootstrap/default for new instances. Admin install/remove is:

```sh
sudo ./target/debug/bdroid-rootd admin runtime.install ./bundle
sudo ./target/debug/bdroid-rootd admin runtime.remove <id>
```

It validates `runtime.toml` and `SHA256SUMS`, stages atomically and refuses a referenced
bundle. CLI install/use/rollback and image install/download/use are implemented.

A bundle is the harness runtime tree plus a manifest, both written by the harness:

```sh
cd ../blackdroid-harness
uv run bdh patch install
uv run bdh bundle build --family nvidia --out /tmp/bundles
```

`bdh bundle build` copies `runtime/waydroid`, writes `SHA256SUMS` (which covers
`patches.json`) and writes `runtime.toml` from the installed patch set. The bundle ID is
`blackdroid-<family>-<release>`; the patch-set tree is the content identity:

```toml
[patch_set]
name = "blackdroid-patches-0.0.0"
tree = "3e15dde6cc1c20aa19a5fcad58286185dd55d008"
features = { "instance-images" = 1, "private-root" = 1, "data-image" = 2, … }
```

`runtime.toml` itself is not covered by `SHA256SUMS`; `bundle_sha256` is the sha256 of
`SHA256SUMS`. Install preflight reads `patches.json` from the tree, requires it to agree
with the manifest, and requires minimum feature versions: `instance-images >= 1`,
`private-root >= 1`, `data-image >= 2`.

## Tests

- `cargo test --workspace` — unit tests, fake JSON-RPC servers, fake translator/adb/lxc paths.
- `cargo test -p bdroidd` covers ADB connect/install/shell, translator install/remove, state,
  boot wait and command construction.
- `cargo test -p bdroid-rootd` covers runtime manifest validation/list, ADB port uniqueness,
  translator apply/remove, runtime init/start/stop with a fake runtime.
- Live acceptance with fake processes is documented in [`status.md`](status.md). It is not a
  hardware proof.
- The CLI smoke sequence: doctor → create → translator install → start → session →
  adb start/connect/install/shell → translator verify → ls → stop → translator remove →
  runtime list.

## Settings

Global settings are a typed registry in `crates/bdroid-cli/src/config/`: each entry names
its scope, owner file, default, apply point and parser. `bdroid config` renders it; host
keys require root and write the file atomically while preserving unrelated lines. A new
global setting is one registry entry, a parser and a test. Per-instance options are not
part of this registry: `create`/`prepare` own them, and `config instance` only shows the
effective values. The decision is [ADR-0024](adr/0024-settings-registry.md).

## Conventions that bite

- Crate roots deny `unwrap`/`expect`/`panic`/`todo`/`dbg!` outside tests; `unsafe_code` is
  forbidden workspace-wide.
- `bdroid-proto` is the only protocol type source; changes need an ADR and a protocol bump.
- `bdroid-core` is pure: file parsing/paths only, no network, no process spawning.
- Substitute at process boundaries in tests (fake binaries, temp `BDROID_HOME`), never
  traits-for-mocks.
- Files are the database: TOML/JSON with `schema_version` + migrations.
- Budgets are machine-checked; raising one needs an ADR.
- Commits: Conventional Commits with the closed scope list.
- Do not mark a feature done without a runnable check and evidence; update
  [`status.md`](status.md) when the real/fake boundary changes.

## Current security caveats

Rootd's socket is 0666 with a uid allowlist; file operations use canonical prefix checks, not
`openat2`. Rootd currently has no private mount namespace, because Waydroid binderfs/LXC mounts
must be visible to the user session. Runtime/image bytes come through admin/one-shot or the
daemon downloader; rootd never has network. Translator downloads still use MD5 pins and
`curl`/`md5sum`/`unzip`. See [`status.md`](status.md), [`SECURITY.md`](../SECURITY.md) and
[ADR-0021](adr/0021-runtime-and-patch-manager.md).
