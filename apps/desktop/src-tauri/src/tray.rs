// SPDX-License-Identifier: GPL-3.0-or-later
//! Tray icon: bring the launcher back and quit it for real.
//!
//! Linux draws the icon as a StatusNotifierItem. A host (the desktop panel) is
//! optional at the distro level, so the tray is only created when one owns the
//! session-bus name. Otherwise the window keeps its previous behaviour:
//! closing it exits (ADR-0051).
//!
//! The `tray-icon` ksni backend is enabled in `Cargo.toml`: Tauri's default
//! AppIndicator backend emits no click events on Linux and always opens the
//! menu on left click.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use bdroid_core::Language;
use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

/// The tray is off until the user turns it on in Settings.
#[derive(Debug, Deserialize, Serialize)]
struct Preference {
    #[serde(default = "default_enabled")]
    enabled: bool,
}

fn default_enabled() -> bool {
    false
}

/// Whether the window starts visible. `--hidden` only wins with a real icon.
pub(crate) fn plan(active: bool, hidden: bool) -> bool {
    !(active && hidden)
}

/// Tray state owned by the app. `available` is fixed for the process lifetime;
/// `active` follows the user preference and whether the icon was built.
pub(crate) struct State {
    available: bool,
    /// The window was hidden by its close button and must be remapped.
    hidden: AtomicBool,
    inner: Mutex<Inner>,
}

struct Inner {
    enabled: bool,
    tray: Option<TrayIcon>,
}

impl State {
    pub(crate) fn active(&self) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        inner.enabled && inner.tray.is_some()
    }
}

#[derive(Serialize)]
pub(crate) struct Status {
    /// A StatusNotifier host exists, so an icon can be seen.
    available: bool,
    /// The icon is currently shown; closing the window hides it.
    active: bool,
}

/// Create the initial state and the icon when the preference and the desktop
/// allow it. Call before creating the window.
pub(crate) fn init(app: &AppHandle) -> State {
    let available = watcher_present();
    let enabled = load_preference(&preference_path(app)).unwrap_or(false);
    let tray = if available && enabled {
        build(app)
    } else {
        None
    };
    State {
        available,
        hidden: AtomicBool::new(false),
        inner: Mutex::new(Inner { enabled, tray }),
    }
}

/// Whether closing the window should hide it. Read at close time so the
/// Settings toggle applies without a restart.
pub(crate) fn active(app: &AppHandle) -> bool {
    app.try_state::<State>().is_some_and(|state| state.active())
}

/// Remember that the close button hid the window. On Wayland Tauri can keep
/// reporting such a window as visible, so the next open forces hide/show.
pub(crate) fn note_hidden(app: &AppHandle) {
    if let Some(state) = app.try_state::<State>() {
        state.hidden.store(true, Ordering::Release);
    }
}

pub(crate) fn take_hidden(app: &AppHandle) -> bool {
    app.try_state::<State>()
        .is_some_and(|state| state.hidden.swap(false, Ordering::AcqRel))
}

#[tauri::command]
pub(crate) fn tray_status(app: AppHandle) -> Status {
    let state = app.state::<State>();
    Status {
        available: state.available,
        active: state.active(),
    }
}

/// Persist the preference and show or hide the icon immediately. A build
/// failure leaves the preference untouched.
#[tauri::command(async)]
pub(crate) fn tray_set_enabled(app: AppHandle, enabled: bool) -> Result<Status, String> {
    let path = preference_path(&app);
    {
        let state = app.state::<State>();
        if enabled && !state.available {
            return Err("this desktop has no StatusNotifier host".to_owned());
        }
        let mut inner = state
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if enabled {
            if inner.tray.is_none() {
                inner.tray = build(&app);
            }
            let tray = inner
                .tray
                .as_ref()
                .ok_or_else(|| "cannot create the tray icon".to_owned())?;
            tray.set_visible(true).map_err(|error| error.to_string())?;
        } else if let Some(tray) = inner.tray.as_ref() {
            tray.set_visible(false).map_err(|error| error.to_string())?;
        }
        inner.enabled = enabled;
    }
    store_preference(&path, enabled).map_err(|error| error.to_string())?;
    let state = app.state::<State>();
    Ok(Status {
        available: state.available,
        active: state.active(),
    })
}

/// Create the tray. The app's resource table keeps the icon alive after this
/// function returns.
fn build(app: &AppHandle) -> Option<TrayIcon> {
    let icon = app.default_window_icon().cloned()?;
    let labels = labels(ui_language());
    let open = MenuItem::with_id(app, "open", labels.open, true, None::<&str>).ok()?;
    let separator = PredefinedMenuItem::separator(app).ok()?;
    let quit = MenuItem::with_id(app, "quit", labels.quit, true, None::<&str>).ok()?;
    let menu = Menu::with_items(app, &[&open, &separator, &quit]).ok()?;
    TrayIconBuilder::new()
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => crate::show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::show_main(tray.app_handle());
            }
        })
        .build(app)
        .ok()
}

fn preference_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("tray.json")
}

/// A missing or unreadable file keeps the default: the tray is off.
fn load_preference(path: &Path) -> Option<bool> {
    let text = std::fs::read_to_string(path).ok()?;
    let preference: Preference = serde_json::from_str(&text).ok()?;
    Some(preference.enabled)
}

fn store_preference(path: &Path, enabled: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string(&Preference { enabled })
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    std::fs::write(path, text)
}

/// An icon with no host would be invisible, and hiding the only window with no
/// way back is worse than no tray. Ask the session bus. `NameHasOwner` takes one
/// string argument, so the parameters must be a one-element tuple; a bare string
/// variant makes GLib reject the call.
fn watcher_name() -> glib::Variant {
    use glib::variant::ToVariant;

    ("org.kde.StatusNotifierWatcher",).to_variant()
}

fn watcher_present() -> bool {
    let Ok(connection) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return false;
    };
    let parameters = watcher_name();
    let reply = connection.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&parameters),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        gio::Cancellable::NONE,
    );
    reply
        .ok()
        .and_then(|value| value.get::<(bool,)>())
        .is_some_and(|(owned,)| owned)
}

/// The language the launcher is configured to use, resolved for the menu.
fn ui_language() -> Language {
    bdroid_core::load_user_config(&bdroid_core::config_path())
        .map(|config| config.language)
        .unwrap_or_default()
        .resolved()
}

struct Labels {
    open: &'static str,
    quit: &'static str,
}

fn labels(language: Language) -> Labels {
    match language {
        Language::Ru => Labels {
            open: "Открыть blackdroid",
            quit: "Выход",
        },
        _ => Labels {
            open: "Open blackdroid",
            quit: "Quit",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{labels, load_preference, plan, store_preference};
    use bdroid_core::Language;

    #[test]
    fn without_a_tray_the_window_always_shows() {
        assert!(plan(false, false));
        assert!(plan(false, true));
    }

    #[test]
    fn a_tray_can_start_hidden() {
        assert!(plan(true, false));
        assert!(!plan(true, true));
    }

    #[test]
    fn labels_follow_the_launcher_language() {
        assert_eq!(labels(Language::Ru).quit, "Выход");
        assert_eq!(labels(Language::En).quit, "Quit");
        assert_eq!(labels(Language::System).open, "Open blackdroid");
    }

    #[test]
    fn the_preference_is_off_by_default_and_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("tray.json");
        assert_eq!(load_preference(&path), None);
        store_preference(&path, true).expect("store");
        assert_eq!(load_preference(&path), Some(true));
        store_preference(&path, false).expect("store");
        assert_eq!(load_preference(&path), Some(false));
        std::fs::write(&path, "not json").expect("write");
        assert_eq!(load_preference(&path), None);
    }

    #[test]
    fn the_watcher_query_is_a_tuple() {
        assert_eq!(super::watcher_name().type_().as_str(), "(s)");
    }
}
