# Launcher UI and display lifecycle

Status: draft, 2026-11-20. The UI decisions come from the design questions answered on
2026-11-20; window reattach is implemented (ADR-0046).

Related: [`ux.md`](ux.md) (desktop flows), ADR-0005 (UI stack), ADR-0031 (shell
supervision), ADR-0032 (headless), ADR-0033 (detach), ADR-0035 (session restarts a
running guest), ADR-0045 (window state).

## Product shape

A control centre, not an admin table and not a storefront: GNOME Boxes by intent, Docker
Desktop by density. The first screen answers three questions: is the host ready, what
instances exist, and what can I do now. Technical inventory lives in Doctor.

- Window: 1100×720 default, remembers size and position, minimum 900×600.
- Density: comfortable.
- Theme: System / Light / Dark in Settings. Zinc base; colour only for state
  (`running` green, `starting`/`stopping` amber, `broken`/error red, `stopped` grey).
  State is always icon + text, never colour alone.
- Language: System / English / Русский. One small dictionary, no i18n dependency yet.
- Keyboard: Ctrl+K command palette, Ctrl+N create, Enter open, Esc close. Visible focus
  rings.
- Live data: `events.subscribe` for state and window changes; a slow fallback poll only
  while the subscription is down.
- Errors: inline banner with a human sentence, one action, and a details disclosure.
  Destructive confirmation names the instance and what will be removed.

## Frame

- Sidebar: **Instances**, **Runtime**, **Images**; at the bottom **Doctor** and
  **Settings**.
- No global status dump at the bottom. One daemon pill (online/offline, version) that
  links to Doctor.

## Home: Instances

- Health line: `System ready · daemon 0.1.0` or `2 issues · Open Doctor`. Full checks are
  in Doctor; the home line is a summary, not a second doctor.
- First-run checklist when something is missing: Host check, Runtime, Image, First
  instance. Each row has a state and one action; the card disappears when complete.
- Toolbar: search, state filter, List/Grid toggle, **New instance**.
- List row: state dot, name, state, runtime, image, ADB, primary action, `⋯` menu.
  - Stopped: `Start`, `⋯` (Details, Delete, Reset).
  - Running with the window open: `Stop`, `⋯`.
  - Running and detached: `Open window`, `Stop`, `⋯`.
  - Starting/Stopping: disabled action plus progress.
  - Broken: `Details`, `Delete`, remedy in the row.
- Grid: the same data without previews, 2–3 cards per row.
- The whole row or grid card opens the instance page; the primary action and `⋯`
  menu sit above that link and keep their own clicks.
- Empty state: icon, `No instances yet`, **Create**.
- Loading: skeleton rows; never a blank window.

## Instance page

A separate route. A sticky header keeps back, name, state, runtime, image, display mode,
ADB and the primary action in view, plus the window badge for shell instances. A jump
strip moves to Overview, Controls, Apps, Configuration and Diagnostics; targets stop clear
of the header even when it wraps. Sections:

- **Status**: boot completed, foreground package, window state, last error.
- **Bindings**: grouped into runtime & image, display and compatibility; runtime, image set,
  translator, display mode, scale, re-prepare.
- **Display & performance**: grouped into display (resolution, density, refresh), resources
  (CPU, memory limits) and renderer & access (GPU, native GL, ADB); advanced limits collapse.
- **ADB**: port, guest IP, serial, connect state.
- **Details**: collapsible JSON for bug reports.

Actions by state:

| State | Actions |
|---|---|
| Stopped | Start, Delete, Reset (data erasure) |
| Starting / Stopping | none; progress and event log |
| Running, window open | Stop |
| Running, detached | Open window (reattach), Stop; Restart with window as the fallback |
| Running, headless | Stop |
| Running, direct | Stop; the window belongs to the host compositor |
| Frozen | Stop |
| Broken | Delete, copy remedy |

Delete refuses a running instance: stop first. Reset is allowed only while stopped and
always erases Android data; the confirmation says so. No disabled buttons for features
that do not exist.

## Create

One form, advanced fields collapsed:

- Name.
- Runtime: Auto (default) or an installed bundle.
- GPU mode: Auto (resolved with `gpu.status`) or a concrete mode.
- Images: Auto or installed system/vendor pairs.
- Advanced: display mode (shell/headless/direct), scale.

An inline plan shows the resolved runtime, images, GPU mode and errors. **Create** is
blocked while the plan has errors. V1 only offers installed payloads; downloads and
`pkexec` installs stay in the CLI until the Runtime/Images actions land. After create,
go to the instance page; Start is a separate action.

## Runtime and Images

- Runtime: cards grouped by family (mesa/nvidia) with icon/count headings, badges
  `default`, `in use`, `cached`, `broken`, modes, version and size. Cached bundles install
  or are removed from the cache; an installed non-default bundle can become default. The
  catalog lists missing bundles with size/modes and a Download action that turns into
  Cancel while the operation runs.
- ARM translators: the resolved `auto` policy sits under the heading; cached payloads show
  their size and users and can be removed after a confirmation, missing ones offer Download.
- Images: channel cards with variant, size, `installed`/`cached`/`catalog`, users and
  actions aligned at the bottom of the card; removal is the header icon, install/download
  the primary action.
- Catalog errors are warnings; local rows remain visible. The image catalog fallback names
  the failure and offers Retry.

## Settings and Doctor

- **Settings**: General, Instances, Graphics, Updates, System and Maintenance tabs; theme,
  language, window behaviour, tray, start at login, shortcuts, host GPU mode/native GL,
  instance limit, update checks, config registry, cache and uninstall.
- **Doctor**: host checks (binder, Wayland, LXC, python/curl/unzip/adb, GPU, daemon,
  rootd, official image), render nodes and GPU modes with translated state badges,
  daemon socket/version, copy report and the daemon log disclosure with copy. Refresh
  reloads both the host report and the daemon status. The full check currently lives in
  the CLI; the launcher may call `bdroid doctor --json` through a small Tauri command as a
  temporary bridge.

## Tray and closing

- The tray is off by default. With the Settings switch on and a StatusNotifier host present,
  the launcher keeps a tray icon: **Open blackdroid** (left click on the icon, or the menu
  item) and **Quit** (right-click menu). Close hides the window; the autostart entry starts it
  hidden in the tray. Quit ends only the launcher, never a daemon or instance.
- Without a host (e.g. GNOME without the AppIndicator extension), the switch is unavailable,
  close quits and autostart opens the window.

## Display modes

| Mode | Host window | Input | Close behaviour | Reopen |
|---|---|---|---|---|
| `shell` | Owned by `bdroid-shell` | Shell keymaps/pointer | Detach; guest keeps running | Reattach (proposed) |
| `headless` | None; offscreen EGL | ADB only | No window to close | Not applicable |
| `direct` | Owned by the host compositor | Host compositor | Waydroid decides | Not tracked by blackdroid |

`WindowState` is `open`, `detached`, `headless`, or absent. For `direct`, the field is
absent because blackdroid does not own the window; the UI shows "Direct · host window"
from `display_mode`, not "detached".

## Start, stop, open

- **Start** = `instance.up`: boot if needed, wait for Android and connect ADB. For `shell`
  it opens the window; for `headless` it renders offscreen; for `direct` the host
  compositor shows the guest. Idempotent on a running instance.
- **Stop** = `container.stop`: stop the session, shell, ADB server and container.
- **Open** must never call `session.start` on a running guest: ADR-0035 restarts it. Open
  is a separate `window.open` action (below), or an explicit **Restart with window**
  (`stop` + `start`) that warns that Android state will be lost.
- `container.start` (CLI `bdroid container start`) is a low-level operation; the launcher
  does not expose it. The UI must not use it as Start.

## Detached windows: reattach (ADR-0046)

Closing the window destroys the toplevel and keeps the guest rendering offscreen
(ADR-0033). The shell now keeps its winit event loop alive and can create a new window on
it; the guest socket and Android session are untouched.

- **Smithay fork:** `WinitEventLoop::create_window` / `release_window`,
  `winit::init_from_window`; window events are filtered by `WindowId`.
- **Shell:** pumps winit directly, swaps between the window and headless sinks, and binds
  `$XDG_RUNTIME_DIR/bdroid-shells/<name>.ctl`. The only command is `open`; the reply is
  `window open` or `error …`. The shell also mirrors `open`/`detached`/`headless` to
  `<name>.window` so a daemon restart does not lose the state.
- **Daemon:** `window.open` accepts only a running `shell` instance in `detached`, sends
  `open`, waits for the ack, and sets `WindowState::Open`. `hello.features` lists it.
  `stop` removes the control and state files.
- **Fallback:** if the shell is old or does not answer, offer **Restart with window**
  (`stop` + `start`) and warn that Android state is lost.

Live check: close + open keeps the same guest PID, boot id and foreground app, with no
reboot.

## Session supervision gap

`session.start` drops the Waydroid session child after boot. If that child exits, the
container may stay `Running` with no Android session, especially in `direct` mode where
no shell exists. Proposed fix: track the session child like the shell child and stop the
instance on an unexpected exit; mark intentional stops so the monitor does not race
them. This also makes direct mode honest instead of leaving a half-dead instance.

## Interaction rules (agreed 2026-11-20, before feature expansion)

- **Modal vs page.** Short forms that keep the list context (create instance, confirmations,
  palette) are modals with a blurred overlay. Anything worth linking to or exploring deeply
  (instance page, doctor, runtime, images) is a route. Never both for the same thing.
- **Notifications.** Transient results (action failures, op errors) go to the toast host,
  never to page banners. Banners stay only for persistent page-level failures (daemon down).
- **Plurals.** Any interpolated count uses `key.<one|few|many|other>` resolved through
  `Intl.PluralRules` for the active locale. No hand-rolled plural strings in components.
- **Long operations.** Anything that can run over ~2 s runs as a daemon op: progress and
  `op.cancel` via events, shown in the operations strip. Buttons never fake a spinner
  without a cancellable op behind it.
- **Keyboard.** Every activatable element has a visible `:focus-visible` ring; Esc closes
  overlays; arrows + Enter drive the palette. New controls must follow this.
- **URL state.** Filter/search state of a list lives in the hash query (deep-linkable);
  user preferences (view mode, sidebar) live in localStorage.

## CLI → launcher port map (2026-11-20)

| CLI | Launcher | Notes |
| --- | --- | --- |
| `list`, `status` | Instances list + detail | live fields via events; poll only when the subscription is down |
| `create` | New instance modal | `instance.plan` summary line |
| `up` | Start button | idempotent boot + ADB |
| `stop`, `open`, `delete`, `reset` | buttons + menu | delete/reset behind confirm |
| `logs` | detail Logs card, Doctor Daemon log | session/shell/rootd tails |
| `image use` | detail Bindings picker | stopped only, confirm dialog |
| `runtime default` | Runtime page Make default | |
| `runtime catalog`, `runtime download`, `op cancel` | Runtime page catalog section | rows with size/modes; Download runs the op and turns into Cancel while active, row leaves on success |
| `image download --official` | Images page Download button | official catalog entries only; op progress in the button, which turns into Cancel while active |
| `bugreport` | Doctor page Bug report button | CLI bridge writes the bundle into ~/Downloads |
| `adb ui_dump` | detail Controls "UI tree" dialog | filter, click copies tap coordinates, Save XML to Downloads |
| `translator list`, `translator download` | Runtime page ARM translators card | auto resolution under the heading, cached badge and size, Download runs the op |
| `cache clean --kind translator` | Runtime page ARM translators card | confirmed removal of a cached payload; instances that already applied it are named |
| `translator use`, `translator remove`, `translator verify` | detail Bindings translator row | picker (auto/none/libndk/libhoudini) and eraser when stopped; shield verify when running |
| `cache list/clean` | Settings Download cache | purge is destructive-confirm |
| `input key` | detail Controls card | Back/Home/Recents, running only |
| `adb uninstall`, packages list | detail Apps card | third-party packages, running only |
| `adb install` | detail Apps card Install APK | webview file picker → byte-staging → `adb.install` |
| `adb pull` | detail Controls card | path input → daemon temp → moved into ~/Downloads |
| `adb push` | detail Controls card | file picker → byte-staging → guest path (default /sdcard/Download) |
| `instance.prepare` | detail Re-prepare button | options preserved via `waydroid` in `instance.status` |
| `create/prepare --width/--height/--density/--refresh/--cpu-limit/...` | detail Display & performance card | live values, stopped only, applied via re-prepare |
| `runtime use` | detail Bindings runtime picker | stopped, >1 installed runtime, re-prepare afterwards |
| `runtime rollback` | detail Bindings rollback button | stopped, restores previous binding |
| `config list/get/set/unset` | Settings System card | registry rows; runtime_default editable, host keys copy a sudo command |
| `doctor` | Doctor page | host bridge until a daemon RPC lands |
| `adb screenshot` | detail Screen card | 30 s live preview via the host temp file bridge |
| `create --dry-run`, `plan` | detail Preview card | read-only what-if view |
| `session`, `image install`, `wait`, `setup`, `uninstall` | stay in CLI | privileged install bridge or host-level scope |
| `adb shell` | detail Controls console | history with arrows, 15 s timeout marker, last 50 entries |
