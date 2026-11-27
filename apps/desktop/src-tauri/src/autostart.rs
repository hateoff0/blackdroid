// SPDX-License-Identifier: GPL-3.0-or-later
//! XDG autostart entry for the launcher, toggled from Settings.

use std::path::{Path, PathBuf};

const FILE: &str = "dev.bdroid.desktop.desktop";

fn autostart_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    app.path()
        .config_dir()
        .map(|dir| dir.join("autostart").join(FILE))
        .map_err(|error| error.to_string())
}

/// Quote one Exec argument as the desktop entry spec requires.
fn exec_arg(path: &Path) -> String {
    let escaped = path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$")
        .replace('%', "%%");
    format!("\"{escaped}\"")
}

fn entry(exec: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=blackdroid\n\
         Comment=Run Android instances on the host\n\
         Exec={exec}\n\
         Icon=dev.bdroid.desktop\n\
         Terminal=false\n\
         StartupWMClass=dev.bdroid.desktop\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

#[tauri::command]
pub fn autostart_enabled(app: tauri::AppHandle) -> Result<bool, String> {
    Ok(autostart_path(&app)?.is_file())
}

#[tauri::command]
pub fn set_autostart(app: tauri::AppHandle, enabled: bool) -> Result<bool, String> {
    let path = autostart_path(&app)?;
    if !enabled {
        if path.exists() {
            std::fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        return Ok(false);
    }
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    std::fs::write(&path, entry(&exec_arg(&exe))).map_err(|error| error.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{entry, exec_arg};
    use std::path::Path;

    #[test]
    fn exec_paths_are_quoted_and_escaped() {
        assert_eq!(
            exec_arg(Path::new("/usr/bin/bdroid-desktop")),
            "\"/usr/bin/bdroid-desktop\""
        );
        assert_eq!(
            exec_arg(Path::new("/opt/black droid/$bin/bdroid-desktop")),
            "\"/opt/black droid/\\$bin/bdroid-desktop\""
        );
        assert_eq!(
            exec_arg(Path::new("/tmp/a\"b")),
            "\"/tmp/a\\\"b\""
        );
        assert_eq!(exec_arg(Path::new("/tmp/100%")), "\"/tmp/100%%\"");
    }

    #[test]
    fn the_entry_starts_the_launcher() {
        let text = entry(&exec_arg(Path::new("/usr/bin/bdroid-desktop")));
        assert!(text.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(text.contains("Exec=\"/usr/bin/bdroid-desktop\"\n"));
        assert!(text.ends_with("X-GNOME-Autostart-enabled=true\n"));
    }
}
