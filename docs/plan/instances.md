# Instance plan

## Schema 2 (target)

```toml
schema_version = 2
instance.name = "gaming"

runtime_id = "nvidia-multi-1.6.3-mi27"
image_system = "official-a13"
image_vendor = "nvidia-a13"

display.mode = "shell"       # shell | direct
display.scale = "stretch"    # stretch | fit | native

adb.port = 5555
translator = "none"          # none | libndk | libhoudini
```

Current schema 1 has an absolute `[runtime]` block and no image IDs. It is the development
bootstrap, not released user data: 0.0.0 has no users. A developer can delete/recreate an
instance, or convert one with `runtime use`; no migration of every legacy instance is promised.
Schema versions and migrations matter once a released version exists.

## Lifecycle

```
Stopped → Starting(PreparingHost → ContainerUp → AndroidBooting → Ready)
        → Running → Stopping → Stopped
Running → Frozen → Running
any → Broken(reason)   computed from files; never a crash
```

Create:

1. validate name (1..32 lowercase `[a-z0-9-]`, no leading/trailing dash; network alias may be
   shorter), runtime/image binding, available ADB port, enough disk;
2. rootd creates root-owned dirs/config, D-Bus policy, LXC skeleton, binderfs name, bridge
   octet; no image fetch;
3. write `instance.toml` atomically; no partial instance on failure;
4. do not start automatically.

Start:

1. daemon validates binding/state and reserves ADB port;
2. rootd `instance.prepare` (idempotent) and `container.start`;
3. daemon spawns session as the desktop user with the instance runtime and
   `WAYDROID_ROOT`;
4. polls boot (`sys.boot_completed=1`) with a deadline; failure rolls back to Stopped and
   reports `E_START_FAILED` with the step;
5. ADB connect is explicit (current) or automatic when enabled (target).

Stop:

1. stop session (user) then container (root); graceful `lxc-stop -t 30` then force after
   timeout;
2. clear session state in `finally`, tolerate already-unmounted overlay;
3. state `Stopped`; idempotent.

Delete (planned):

1. refuse running without `--force`;
2. stop; kill supervisor; remove D-Bus policy, bridge/nft/rules, binderfs mount and links,
   octet allocation, user data (with confirmation), logs, instance tree, translator marker;
3. never touch images/runtime bundles or other instances.

## ADB

- One `adb -P <port>` server per instance; port allocated 5555–5599 by rootd at prepare,
  persisted in `instance.toml`.
- Guest IP from `/var/lib/misc/dnsmasq.waydroid-<name>.leases`; connect to `<ip>:5555`.
- `adb.start/stop/connect/install/uninstall/shell` are user-daemon operations; rootd does not
  own adb.
- Keys are the standard `~/.android` keys; no custom key path in v1. UI shows the port and
  connection state; stale leases produce a start/session remedy.

## Translators

- Default `none`; libndk/libhoudini only on request.
- Download in `bdroidd` (network), cache, hash; local source supported.
- `rootd translator.apply` requires `Stopped`, writes `overlay/system`, managed props in
  `waydroid.cfg` and a marker; `remove` deletes exactly those files/props.
- `translator.verify` via ADB checks `ro.product.cpu.abilist` for ARM ABIs.
- Current downloader uses MD5/curl/unzip; target sha256 and a size-limited Rust client.
- Never install into a running instance; never touch the shared images.

## Data and cleanup

- Root-owned: `/var/lib/bdroid/instances/<name>/` (config, overlay, rootfs, LXC), bridge
  state, binderfs, octet allocation, D-Bus policy.
- User-owned: `$HOME/.local/share/bdroid/` (data dir, session logs), `$HOME/.config/bdroid/`
  (preferences), `$HOME/.local/state/bdroid/` (logs).
- Overlay is per instance; translator props live in the instance cfg.
- `delete` owns only instance artifacts; runtime/images are shared and remain.

## Failure rules

- Create/prepare failure leaves no half instance; keep a `.log` for diagnosis.
- Start failure rolls back in reverse and reports the step; no retry loop.
- Broken state is visible in `ls` with the reason; `delete` still works.
- A duplicate MAC/octet/name is refused during prepare, not at boot.
