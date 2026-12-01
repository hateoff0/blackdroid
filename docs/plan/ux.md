# CLI and desktop UX plan

## CLI shape

```
bdroid schema                              # JSON command tree and exit codes
bdroid doctor [--json]
bdroid setup [--check|--dry-run] | uninstall [--purge] [--yes]  # implemented (pkexec)
bdroid create NAME [--runtime auto|ID] [--mode shell|direct|headless] [--scale stretch|fit|native] \
  [--image auto|ID [--image-vendor ID]] [--translator auto|none|libndk|libhoudini] \
  [--gpu-mode auto|mesa|nvidia-prolapse|glibc-shim|venus] [--native-gl] \
  [--dry-run] [--yes] [--offline] [--base-url URL]
bdroid gpu                                  # host renderers, assets and the default
bdroid container start NAME                 # low-level: supervisor only, no Android
bdroid stop|session NAME
bdroid start NAME                           # boot if needed, start/connect ADB (idempotent)
bdroid ls [--wide] [--json]                 # platform default: id, state, mode, ADB
bdroid info NAME                            # every binding plus live state/boot/ADB port
bdroid logs NAME [--shell] [--lines N]      # local tail; no daemon, works when it is down
bdroid logs --rootd [--lines N]             # /var/lib/bdroid/logs/rootd.log
bdroid bugreport [--out DIR]                # local evidence dir; refuses an existing path
bdroid delete NAME [--force] [--yes]       # implemented; --force stops a running container
bdroid reset NAME --data [--yes]            # stopped instance; erases Android user data
bdroid input tap NAME X Y | swipe NAME X1 Y1 X2 Y2 [--duration MS] |
             text NAME TEXT | key NAME KEYCODE|NUMBER
bdroid adb start|stop|connect|install|uninstall|shell NAME …
bdroid adb pull NAME REMOTE LOCAL           # guest file to an absolute host path
bdroid adb screenshot NAME [--out FILE]     # guest framebuffer to a host PNG
# adb shell: --json, --timeout SECS, --exit-code; stdout/stderr stay separate
# live connect/shell/pull/screenshot tested
bdroid translator list                         # catalog, cache state, instance bindings
bdroid translator download libndk|libhoudini   # cache only; no instance change
bdroid translator use NAME [--translator libndk|libhoudini] [--source DIR]
bdroid translator remove|verify NAME
bdroid runtime list [--refresh] [--available] [--installed]
bdroid runtime patches ID                    # base, patch set, tree, feature versions
bdroid runtime download ID                   # cache only; no root
bdroid runtime install ID|BUNDLE             # cached id or a local directory (pkexec)
bdroid runtime remove ID                     # pkexec admin
bdroid runtime default ID                    # user config
bdroid runtime use NAME ID
bdroid runtime rollback NAME
bdroid image list [--installed] [--refresh] [--variant] # official catalog + installed
bdroid image download ID|--url URL|--official        # cache only; no install
bdroid image install ID|PATH|--url URL|--official    # local/URL admin
bdroid image remove ID
bdroid cache list                                    # downloaded runtimes, images and translators
bdroid cache clean [--kind runtime|image|translator] [--id ID] [--all]
bdroid library                                      # one table across every artifact kind
bdroid info NAME
```

Rules:

- readers accept `--json`; output is stable, one object/array per command;
- mutating commands report the exact thing changed and whether it applies next start;
- exit codes: 0 ok, 1 operational failure, 2 usage, 3 refused/precondition, 130 interrupt;
  the same mapping covers local failures before any daemon call (argument validation is 2,
  a refused precondition or a missing `--yes` is 3, a declined prompt is 130);
- errors are `message` + `hint` + stable kind; no traceback in normal output; an
  unreachable daemon socket is `E_DAEMON_UNAVAILABLE` with a start/doctor hint, and
  unexpected local failures are `E_INTERNAL`;
- `bdroid schema` prints the command tree, flags, defaults, possible values, aliases,
  every stable error kind with its exit code, and the exit-code contract as one JSON
  object, without contacting the daemon; `--help --json`
  returns the same object instead of the human help page;
- `bdroid input` quotes text for the guest shell, rejects control characters and shell
  syntax in key codes, and bounds swipe duration to 1–60000 ms; a failed guest input
  returns a non-zero CLI status, while `--json` still reports the full `AdbOutput`;
- destructive commands require an explicit name and confirmation; `delete` prompts unless
  `--yes` is set, stops a running container only with `--force`, and refuses to infer
  consent when stdin is not a terminal or `--json` is set; `reset --data` additionally
  needs a stopped instance and `--yes`, and keeps the instance and its bindings;
  `uninstall --purge` confirms before stopping instances and needs `--yes` in `--json` or
  non-interactive use;
- `--runtime auto` is the default; explicit IDs are shown in errors;
- `--translator auto` resolves once at create from the CPU (`libhoudini` on Intel x86_64,
  `libndk` otherwise, `none` on ARM) and the instance file stores the concrete value;
- `--image auto` (the default when omitted) follows the runtime manifest's image requirements,
  preferring installed ids, then cached, then catalog ids;
- `create` shows one plan; downloads and privileged installs require one confirmation,
  `--yes` skips it, `--offline` refuses network access, `--dry-run` prints the plan and stops;
- `ls --wide` and `info NAME` show runtime, image, translator, GPU and ADB bindings;
- `cache list` is local-only; `download` never installs and `install` never downloads by id;
- admin actions print the exact `pkexec` command and never prompt for a password inside a
  daemon; in `--json` mode they stream privileged output to stderr and print one
  `{command, exit_code}` object on stdout, while installs embedded in `create` print
  nothing so the command still emits exactly one object. A non-zero privileged exit fails
  the command with the usual `message/hint/kind/exit_code` object (2 usage, 3 refused,
  130 cancelled, otherwise 1).

### Runtime list

```
ID                              FAMILY   VERSION  FEATURES  MODES                        STATUS
blackdroid-nvidia-0.0.0         nvidia   1.6.3    31        nvidia-prolapse, glibc-shim… installed, default
blackdroid-mesa-0.0.0           mesa     1.6.3    31        mesa                         in use by 2, update available
```

Current `runtime list` shows family/version/modes, installed state, per-instance usage and
broken entries. Update states are not implemented. Broken entries remain removable and
never crash the reader.

### Install/progress

```
verify manifest… ok
verify files… ok
check host… ok
activate… ok
installed blackdroid-nvidia-0.0.0
```

Failures name the phase and leave no partial runtime. Admin operations may be cancelled only
before the atomic activate; after that they are complete.

### Create summary

```
runtime:  blackdroid-nvidia-0.0.0 (auto, NVIDIA detected)
mode:     A (ANGLE over native Vulkan)
images:   system official-a13, vendor nvidia-a13
adb:      port 5555
applies:  next start
```

If `--mode` is unavailable: `mode G is not in runtime …` plus the missing asset and a remedy.
No silent mode substitution.

## Desktop (scaffold, G)

Detailed launcher UI decisions: [`launcher-ui.md`](launcher-ui.md).

The Tauri window and its generic `rpc` bridge are scaffolded; the flows below are the target.
Hub: launcher navigation sidebar (Instances, Runtime, Images, Settings) + main panel. This
sidebar is part of the launcher; the in-window sidebar over the guest is a separate surface
(below).

### First run

1. **Host check**: binder, Wayland, LXC, GPU, daemon/rootd; each PASS/FAIL with a remedy.
2. **Setup**: one visible admin prompt; progress; no silent root.
3. **Runtime**: recommended card (auto by GPU) + Install/Set default.
4. **Images**: choose channel/variant; download with size, progress, cancel, hash.
5. **Create**: name, runtime (advanced), mode (advanced; recommended hidden), scale.
6. **Done**: Start.

### Runtime manager

- Cards grouped by family; badges `default`, `in use`, `broken`, `update available`.
- Details: version, base, patch-set name/count/tree, WDN version, modes, images, validation,
  instances.
- Actions: Set default, Install…, Remove (disabled with reason while in use), Details.
- No editable IDs, no path fields in the normal UI; advanced/copy JSON only.
- Update is install-new + explicit bind/rollback.

### Instance details

- Status: `Stopped`, `Starting`, `Running`, `Stopping`, `Frozen`, `Broken` (no start
  substeps; `instance.status` does not report them).
- Runtime, image set, mode, scale, ADB port/state, translator.
- Start/Stop, Open window (a running, detached shell), ADB connect, Install APK, Runtime
  change (disabled while running with “stop first”), Rollback, Delete. Closing the window
  detaches the instance: it keeps running without a window. Reopening calls `window.open`
  and does not restart the guest (ADR-0046); if the shell cannot answer, the fallback is
  Stop + Start with an explicit warning.
- Broken binding banner with remedy and copyable details.

### In-window sidebar and overlay

`bdroid-shell` renders a sidebar and a HUD overlay with egui over the guest frame (ADR-0005).
They are not separate windows and not Vue pages.

- Sidebar: instance status, start/stop, keymap profile, ADB state, FPS/notifications and
  quick actions. Complex flows stay in the launcher.
- Overlay: minimal, input-transparent except for its own controls; no blocking dialogs over
  gameplay.
- Both use the launcher's design tokens (colours, spacing, font) but not its Vue components.
- They live with the shell. Closing the window detaches the instance (ADR-0033); the panels
  render only with the window, and the launcher is the way to reopen it (ADR-0046).

### Errors and honesty

- Human sentence + one action button; “Show details” for JSON/logs.
- Never hide a refusal; no “retry until it works”.
- “Applies next start” whenever a stopped-only change is queued.
- Destructive confirmation names the instance and what will be removed; user data removal is
  a separate checkbox.
- Accessibility: keyboard-first, focus rings, labels, no color-only state; en/ru strings;
  no untranslated protocol jargon in primary UI.

### Localization and formatting

- UI strings en/ru; IDs, paths and JSON details stay literal.
- Numbers: sizes in MiB/GiB, durations in seconds, versions verbatim.
- Empty states: runtime manager “No runtimes installed” + Install; instances “No instances” +
  Create.

## Non-goals

- Registering a runtime from an arbitrary path in the UI.
- Editing manifest fields or patches.
- Auto-updating a running instance; auto-downloading proprietary images/translators without
  consent.
- Showing the C/D source-NVK experiments in the product; they stay harness-only.
