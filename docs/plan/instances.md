# Instance plan

## Schema 3 (current)

```toml
schema_version = 3
instance.name = "gaming"

runtime_id = "nvidia-multi-1.6.3-mi27"
image_system = "official-a13"
image_vendor = "nvidia-a13"

display.mode = "shell"       # shell | headless | direct
display.scale = "stretch"    # stretch | fit | native

adb.enabled = true
adb.port = 0                 # runtime state only; ADR-0007
translator = "none"          # none | libndk | libhoudini

[waydroid]
gpu_mode = "nvidia-prolapse" # mesa | nvidia-prolapse | glibc-shim | venus
native_gl = false            # only nvidia-prolapse and glibc-shim have their own GLES
```

Schema 3 names the renderer and splits `native_gl` from it. `--gpu-mode auto` resolves once
at create from the host renderer (NVIDIA → `nvidia-prolapse`, other render node → `mesa`) and
stores the concrete name. Schema 2 stored both in one value (`angle`, `native`, `glibc_shim`,
`glibc_shim_native`, `venus`); those names are read on load and migrate to `gpu_mode` +
`native_gl`. Schema 1 absolute `[runtime]` data is
development bootstrap, not released user data. A developer can delete/recreate an instance,
or convert it with `runtime use`; no migration of every legacy instance is promised in the
pre-release line. Schema versions and migrations matter once a released version exists.

## Lifecycle

```
Stopped → Starting(PreparingHost → ContainerUp → AndroidBooting → Ready)
        → Running → Stopping → Stopped
Running → Frozen → Running
any → Broken(reason)   computed from files; never a crash
```

Create:

1. validate name (1..32 lowercase `[a-z0-9-]`, no leading/trailing dash; network alias may be
   shorter), runtime/image binding, renderer against the runtime family and host assets
   (`bdroid gpu`), available ADB port, enough disk;
2. rootd creates root-owned dirs/config, D-Bus policy, LXC skeleton, binderfs name, bridge
   octet, static guest IP; no image fetch;
3. write `instance.toml` atomically; no partial instance on failure;
4. do not start automatically.

Start:

1. daemon validates binding/state and reserves ADB port;
2. rootd `instance.prepare` (idempotent) and `container.start`;
3. daemon spawns session as the desktop user with the instance runtime and
   `WAYDROID_ROOT`;
4. polls boot (`sys.boot_completed=1`) with a 600 s deadline; failure reports
   `E_START_FAILED` and rootd cleans stale `latest`/init markers on next start;
5. ADB start/connect is explicit after session; rootd stages the user ADB key during prepare.


Stop:

1. stop session (user) then container (root); graceful `lxc-stop -t 30` then force after
   timeout;
2. clear session state in `finally`, tolerate already-unmounted overlay;
3. state `Stopped`; idempotent.

The daemon supervises the shell child and treats an exit it did not request as a stop request
(ADR-0031). A shell crash is handled the same way. Closing the window does not exit: the
shell detaches it, keeps the compositor and the Wayland socket alive and renders into an
offscreen target until `bdroid stop` (ADR-0033). Reopening a detached window is not available
yet. `display.mode=headless` runs the same compositor without a host window, renders offscreen
and exposes no host input; control is ADB-only (ADR-0032). `display.mode=direct` starts no
shell and uses the inherited host display.

Delete (planned):

1. refuse running without `--force`;
2. stop; kill supervisor; remove D-Bus policy, bridge/nft/rules, binderfs mount and links,
   octet allocation, user data (with confirmation), logs, instance tree, translator marker;
3. never touch images/runtime bundles or other instances.

## ADB

- One `adb -P <port>` server per running instance; the daemon allocates 5555–5599 on start
  and records it in `$BDROID_HOME/adb/<name>.port`. `instance.toml` keeps `port = 0`; a
  stopped instance holds no port (ADR-0007). `ls`, `info` and `instance.status` read the
  live record.
- Guest IP is allocated by rootd as bridge gateway + 1 (currently one guest per bridge) and
  published via `InstanceNetwork`/session; the daemon connects `<ip>:5555`. Live evidence:
  192.168.241/242/243.2:5555.
- `adb.start/stop/connect/install/uninstall/shell` are user-daemon operations; rootd does not
  own adb.
- Keys are the standard `~/.android/adbkey.pub` keys, staged into
  `~/.local/share/waydroid-<name>/permissions.config` by rootd; no custom key path in v1.
  Live evidence: authorized `adb shell`, no manual key copy. UI shows the port and
  connection state.


## Translators

- Default `none`; libndk/libhoudini only on request.
- Download in `bdroidd` (network), cache, hash; local source supported.
- `rootd translator.apply` requires `Stopped`, writes `overlay/system`, managed props in
  `waydroid.cfg` **and** `waydroid_base.prop` (base props are what init consumes), plus a
  marker. `remove` deletes exactly those files/props. Live libndk and libhoudini verified the
  ABI; remove restores x86_64/x86. On libhoudini an arm64-v8a-only Termux APK installed,
  launched and executed ARM binaries (44 `houdini` execs); after removal the same APK was
  rejected with `INSTALL_FAILED_NO_MATCHING_ABIS`.
- `translator.verify` via ADB checks `ro.product.cpu.abilist` for ARM ABIs.
- Current downloader uses MD5/curl/unzip; target sha256 and a size-limited Rust client.
  Local `--source` path works; translator download live evidence covers libndk and libhoudini.
- Never install into a running instance; never touch the shared images.

## Data and cleanup

- Root-owned: `/var/lib/bdroid/instances/<name>/` (config, overlay, rootfs, LXC,
  `init.log`/`container.log`), bridge state, binderfs, octet allocation, D-Bus policy.
- User-owned: `$HOME/.local/share/waydroid-<name>/` (session data/binder, ADB permissions),
  `$HOME/.local/state/bdroid/` (daemon/session logs), `$HOME/.config/bdroid/` (preferences).
  Rootd-owned instance data remains in `/var/lib/bdroid`.

- Overlay is per instance; translator props live in the instance cfg.
- `delete` owns only instance artifacts; runtime/images are shared and remain.
- `reset --data` erases the guest's `data.img` and the user session data dir, then lets
  the next start recreate them. It refuses a non-stopped instance, and keeps
  `instance.toml`, the overlay and every shared artifact.

## Failure rules

- Create/prepare failure leaves no half instance; rootd phase log and `init.log`/`container.log`
  capture diagnosis.
- Start failure rolls back in reverse and reports the step; no retry loop.
- Broken state is visible in `ls` with the reason; `delete [--force]` releases the instance
  (container, bridge/firewall, binderfs, D-Bus policy, tree and the user data dir).
- A duplicate MAC/octet/name is refused during prepare, not at boot.
- Stale LXC session/bridge and init markers are cleaned at prepare/start stop sequence; live
  restart after external `pkill lxc-*` passed.
