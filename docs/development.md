# Development

## Toolchain

- `rustup` with `rust-toolchain.toml` (pinned; MSRV = stable − 2).
- `cargo install cargo-deny` — `cargo xtask ci` runs license/advisory checks with it.
- `bun` — only when `apps/desktop` lands (P2).
- Runtime tools for live work: LXC, binder kernel support, `adb`, `curl`, `unzip`/`md5sum`
  (translators), and for NVIDIA modes the WDN host stack.

## Commands

| Command | What it does |
|---|---|
| `cargo xtask ci` | fmt --check · clippy `-D warnings` · tests · cargo-deny · gen-ts --check · loc · deps · doclint |
| `cargo xtask loc` | LOC table vs per-crate budgets; >150 % fails, files >500 lines warn |
| `cargo xtask deps` | transitive dep counts vs budgets |
| `cargo xtask gen-ts` | TS bindings from `bdroid-proto`; `--check` is the CI mode |
| `cargo xtask commit-lint --title …` | Conventional Commits, closed type/scope lists |
| `cargo xtask hooks install` | `core.hooksPath=.githooks` |
| `cargo xtask doclint` | agent-doc discipline; needs `BDROID_STATE_DIR` or it skips |

`cargo xtask ci` is the same gate as GitHub Actions. Do not push with a red gate.

## Workspace

```
crates/bdroid-proto    JSON-RPC DTOs, error kinds, instance/runtime schema (no I/O)
crates/bdroid-core     paths, names, instance registry, runtime manifest validation
crates/bdroid-client   sync NDJSON client over UDS
crates/bdroidd         user daemon: state, ADB, translator download, runtime list
crates/bdroid-rootd    root service: allowlist, instance prepare/start/stop/status,
                       ADB port allocation, translator apply/remove, runtime list
crates/bdroid-cli      `bdroid` thin CLI
xtask/                 std-only dev tasks
docs/                  contract, status, roadmap, ADRs, this guide
```

`bdroid-shell`, `apps/desktop`, image catalog and runtime install are planned; see
[`roadmap.md`](roadmap.md). The actual state is [`status.md`](status.md).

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
./target/debug/bdroid start gaming
./target/debug/bdroid session gaming
./target/debug/bdroid adb connect gaming
./target/debug/bdroid ls
./target/debug/bdroid stop gaming
```

Rootd uses `/var/lib/bdroid` by default. For a disposable tree use `--home`, `--runtimes-dir`,
`--socket`; the daemon has `--home`, `--root-home`, `--lease-dir`, `--adb`, `--socket`,
`--rootd-socket`. These flags exist for tests and development; the production setup will use
fixed paths and units (`E`).

The current runtime block is a bootstrap shape. Runtime bundles and per-instance bindings are
C2/C3; until then every instance uses the one configured runtime. Admin install/remove is:

```sh
sudo ./target/debug/bdroid-rootd admin runtime.install ./bundle
sudo ./target/debug/bdroid-rootd admin runtime.remove <id>
```

It validates `runtime.toml` and `SHA256SUMS`, stages atomically and refuses a referenced
bundle. The CLI/pkexec surface and instance binding are next.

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
`openat2`. Runtime bundles/images are not installed by an admin flow yet. Translator downloads
use MD5 pins from the upstream prebuilt catalog and shell out to `curl`/`md5sum`/`unzip`.
These are development shapes; see [`status.md`](status.md) and [ADR-0021](adr/0021-runtime-and-patch-manager.md).
