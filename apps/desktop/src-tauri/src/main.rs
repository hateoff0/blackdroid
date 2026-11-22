// SPDX-License-Identifier: GPL-3.0-or-later
//! The Tauri launcher applies the WebKitGTK NVIDIA quirk before Tauri starts
//! (ADR-0005), then hands control to the library entry point.

use std::process::ExitCode;

fn main() -> ExitCode {
    // GTK derives the Wayland app_id from the program name. Keep it on the Tauri
    // identifier so the desktop matches the desktop entry and shows the launcher icon.
    #[cfg(target_os = "linux")]
    glib::set_prgname(Some("dev.bdroid.desktop"));
    webkit2gtk_nvidia_quirk::apply_workaround_with_options(Default::default());
    match bdroid_desktop_lib::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bdroid-desktop: {error}");
            ExitCode::FAILURE
        }
    }
}
