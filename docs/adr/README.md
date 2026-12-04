# ADR index

| # | Title | Status | Gate |
|---|---|---|---|
| 0001 | Pinned runtime bundles with our patch-set | accepted (conditional) | S1 |
| 0002 | Privilege model: user daemon + narrow root daemon + pkexec | accepted | — |
| 0003 | Image catalog: official A13 channels only in v1 | accepted | — |
| 0004 | Instance window drawn by bdroid-shell (Smithay) | accepted (conditional), amended 2026-11-25 (new instances default to fit) | S3 |
| 0005 | UI stack: Tauri launcher, egui in-shell panels | accepted (conditional), amended 2026-11-18 | S4a · S4b |
| 0006 | Input path: host seat to guest `wl_touch` | accepted | S5 |
| 0007 | ADB: one host server per running instance | accepted | shared-server decision or port ceiling |
| 0017 | Keymap profile format: scrcpy-mask JSON | accepted | scrcpy-mask schema change |
| 0018 | Multi-instance = instance-name patch set (S1) | accepted, amended 2026-10-22 (patch set v0 exported; static-address applier withdrawn — superseded by 0019) | S1 acceptance |
| 0019 | Guest network: DHCP on the bridge, host firewall integration required | accepted | S1 acceptance (two guests) · firewalld/nft hosts |
| 0020 | Universal runtime families, GPU-mode mixing and delivery order | accepted | S1 A/B · S2 A/B |
| 0021 | Runtime and patch manager | accepted (C1–C4 and setup E implemented; C5 pending) | C1–C5 |
| 0022 | LOC budget metric | accepted | — |
| 0023 | Per-instance network namespace | proposed (spike complete; deferred) | ADB-over-namespace + rootd veth/NAT policy |
| 0024 | Settings: typed global registry | accepted | desktop settings surface grows |
| 0025 | Relative pointer motion through a scoped Smithay patch | accepted | a Smithay release with `DeviceEvent::MouseMotion` |
| 0026 | Relative FPS look through the native Waydroid pointer FIFO (opt-in) | accepted | a real game that requests pointer capture |
| 0027 | Gamepad input through evdev | accepted | a real controller and a touch game with visible movement |
| 0028 | Per-app keymap profiles selected by the foreground package | accepted | a live instance switching profiles when a game enters the foreground |
| 0029 | Mouse as one absolute touch | accepted | a live touch-only app where a click and drag act as a finger and no pointer appears |
| 0030 | Cast spells with the mouse and a pad | accepted | a live directional ability whose aim follows the mouse or a stick and whose cancel interrupts it |
| 0031 | Closing the instance window stops the instance | accepted, amended 2026-11-17 (close detaches; see 0033) | headless instances or a background/detach mode become a product surface |
| 0032 | Headless instances render to an offscreen EGL target | accepted | a live headless instance answers ADB and has no host window |
| 0033 | Closing the window detaches the instance | accepted | a live instance survives a window close and answers ADB until `bdroid stop` |
| 0034 | Guest network: DHCP owns `eth0`, the static fallback waits for it | accepted | a fresh instance reaches ADB without manual routes and `netd` logs no route error |
| 0035 | `session` on a running instance restarts the guest | accepted | a winit or Smithay reattach path that creates a second window in the same shell process |
| 0036 | Raise the `bdroid-cli` LOC budget for the command surface | accepted | — |
| 0037 | Raise the `bdroid-cli` LOC budget for the agent contract | accepted | — |
| 0038 | Raise the `bdroid-cli` LOC budget for log access | accepted | — |
| 0039 | Raise the `bdroid-cli` LOC budget for the bug-report bundle | accepted | — |
| 0040 | Raise the `xtask` LOC budget for the data-format reference | accepted | a field-table renderer replaces the schema dump |
| 0041 | Generated TypeScript bindings for the RPC contract | accepted | the desktop replaces generated DTOs with a different contract |
| 0042 | One `image.view` inventory RPC | accepted | a second client needs a different merge, or the catalog moves out of the daemon |
| 0043 | Server-pushed events | accepted | a client needs several subscriptions over one connection, or log streaming |
| 0044 | Downloads as cancellable operations | accepted | operation state survives a daemon restart, or `instance.up` adopts the same shape |
| 0045 | Window state is visible | accepted | a launcher needs a state the current `window` field cannot express |
| 0046 | A detached window can be reopened | accepted | met: the patched Smithay rev is published and reachable from CI |
| 0047 | Raise the `src-tauri` LOC budget for the launcher bridge | accepted | a launcher command that needs its own crate, or a generated command layer |
| 0048 | Instance state follows the container, not the Android boot | accepted | a client needs a boot phase that `boot_completed` cannot express |
| 0049 | Rebase the LOC budgets on shipped code | accepted | a crate that needs its budget raised again before `0.1.0`, or a split out of `bdroid-core` |
| 0050 | Keymap editor and HUD in the shell; shared UI language; panel budget | accepted | the editor needs a second writer of profile files, or `bdroid-panel` grows past 3600 production lines |
| 0051 | Launcher tray icon and close-to-tray | accepted | a per-instance tray surface, or the bridge crossing the 150 % LOC gate |
| 0052 | Raise the `src-tauri` LOC budget for the launcher tray | accepted | another launcher change before a split, or a generated command layer |

Originally planned but never recorded: 0008 JSON-RPC transport (D10) · 0009 files-as-database (D11) ·
0010 data layout (D12) · 0011 install method (D13) · 0012 v1.0 boundary (D14/D15) ·
0013 Conventional Commits + generated changelog (D16) · 0014 wrap upstream NVIDIA setup (D18) ·
0015 trust model and catalogs (D19/D20) · 0016 trait rule (principles). Those numbers stay
unused so older notes that cite them keep resolving; experiment decisions simply started at
0017. Use [template.md](template.md).

Experiment-result ADRs number from 0018 (0018 = S1; 0019 = guest network, from T-S1.1; S2 → 0020 …).
