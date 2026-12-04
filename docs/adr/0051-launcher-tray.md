# 0051 – Launcher tray icon and close-to-tray

- **Status:** accepted
- **Date:** 2026-12-03
- **Decisions:** ADR-0005 (UI stack), ADR-0031 (shell window close), ADR-0047/ADR-0052
  (`src-tauri` budget), launcher lifecycle in [`plan/launcher-ui.md`](../plan/launcher-ui.md)
- **Gate:** a per-instance tray surface, or the bridge crossing the 150 % LOC gate

## Context

The launcher exits when its window closes, and the XDG autostart entry opens a window on every
login. A desktop product usually keeps such a window in a tray instead. On Linux, tray icons
are drawn as StatusNotifierItems. Tauri's `tray-icon` dependency pins its AppIndicator backend
on Linux: that backend has no tray click events and every host shows the menu on left click, so
the requested "left click opens the launcher, right click shows the menu" is impossible with it.

The `tray-icon` crate also has a `ksni` backend. Enabling its `ksni` feature (alongside the
feature Tauri already enables) selects that backend at compile time: it talks StatusNotifierItem
and DBusMenu directly, emits `Activate` clicks and does not load `libayatana-appindicator` or
`libappindicator` at runtime. A StatusNotifier host is still optional at the desktop level:
GNOME needs the AppIndicator/KStatusNotifierItem extension, and without a host an icon would be
invisible. Hiding the only window with no way back is worse than no tray.

The tray is a user choice, off by default, next to "Start at login" in Settings.

## Decision

Create the tray only when all three hold: the Settings switch is on, the session bus has an
owner for `org.kde.StatusNotifierWatcher`, and the icon builds. Otherwise the window keeps its
previous behaviour: close exits and `--hidden` is ignored.

- The menu has "Open blackdroid" (show, unminimize, focus), a separator and "Quit", labelled
  from `user.language` at startup.
- Left click on the icon opens/focuses the launcher; right click opens the menu where the host
  follows StatusNotifierItem. The GNOME extension may still show the menu on left click.
- With an active tray, closing the window hides it and the autostart entry starts the app with
  `--hidden`. Without one, close exits, `--hidden` is ignored and autostart opens the window.
- The switch lives in Settings next to autostart and applies immediately: `TrayIcon::set_visible`
  shows or hides the existing icon, and enabling builds it on first use. No restart.
- The preference is `tray.json` in the launcher's app config directory, owned by the launcher
  rather than the shared `config.toml`: no daemon or CLI surface is involved.
- Quit ends the launcher process; daemons, shells and instances keep running.
- The icon reuses the app's default window icon.

On Wayland, a window hidden from `CloseRequested` can still be reported as visible, which makes
`show()` a no-op and leaves the taskbar entry focused but the window unmapped. The close handler
records that it hid the window, and the next open forces a hide/show before focusing. This is a
workaround for the observed Tauri/Wayland state, not a claim that every compositor needs it.

## Consequences

- No AppIndicator package is required at runtime; only a StatusNotifier host. GNOME needs the
  AppIndicator extension. [`docs/install.md`](../install.md) names the host requirement, and
  missing it costs the tray, not the launcher.
- A fresh install has no tray icon until the user turns it on. "Start at login" then opens the
  window unless the tray is also enabled.
- The icon is built before the main window so startup visibility and close behaviour are known
  up front; the app resource table keeps it alive while the process runs.
- An autostart entry left by an older launcher is refreshed at startup when it exists, so it
  gains `--hidden` and the current executable path; a missing entry stays missing.
- The `src-tauri` bridge grows from 723 to 1046 production lines (174 % of the old 600).
  ADR-0052 raises the budget to 1100 (95 %); the next launcher change needs a split or
  another budget ADR.
- Live left/right click behaviour, the hidden autostart entry and the no-host fallback still
  need a click-through; unit tests cover the plan, the preference file and labels.

## Alternatives

- **Keep the AppIndicator backend** — no click events on Linux and left click cannot do anything
  but open the menu.
- **Always create the tray** — the user asked for an off-by-default switch, and an icon without
  a host would be invisible while close-to-tray stranded the window.
- **Store the preference in `config.toml`** — exposes a launcher-only switch to the daemon and
  the `bdroid config` registry for no consumer; a launcher-owned file is smaller.
- **Keep the autostart window visible** — a window on every login is what the hidden start
  removes.
- **A separate tray process or crate** — another workspace and IPC edge for two menu items.
