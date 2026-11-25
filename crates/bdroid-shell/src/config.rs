// SPDX-License-Identifier: GPL-3.0-or-later
//! Command line of the per-instance shell. The daemon passes the guest size and the
//! socket name; a developer can run the same command by hand against a live session.

use std::path::PathBuf;

use clap::{Parser, ValueEnum};

#[derive(Debug, Parser)]
#[command(name = "bdroid-shell", version, about = "Android window shell")]
pub struct Args {
    /// Wayland socket name the guest connects to, e.g. `bdroid-live1`.
    #[arg(long)]
    pub socket: String,
    /// Fixed Android output width, pixels.
    #[arg(long, default_value_t = 1280)]
    pub width: i32,
    /// Fixed Android output height, pixels.
    #[arg(long, default_value_t = 720)]
    pub height: i32,
    /// How the fixed Android output maps into a resized host window.
    #[arg(long, value_enum, default_value_t = ScaleArg::Stretch)]
    pub scale: ScaleArg,
    /// Android output refresh rate, Hz.
    #[arg(long, default_value_t = 60)]
    pub refresh: u32,
    /// Run without a host window: offscreen renderer, no host input, ADB only.
    #[arg(long)]
    pub headless: bool,
    /// Host window title.
    #[arg(long, default_value = "blackdroid")]
    pub title: String,
    /// Instance name reported to the daemon with the window state.
    #[arg(long)]
    pub name: Option<String>,
    /// `bdroidd` socket; the shell reports a detached window to it.
    #[arg(long)]
    pub daemon_socket: Option<PathBuf>,
    /// Unix socket the daemon uses to reopen a detached window.
    #[arg(long)]
    pub control_socket: Option<PathBuf>,
    /// scrcpy-mask JSON profile; bound keys and buttons become guest touches.
    #[arg(long)]
    pub keymap: Option<PathBuf>,
    /// Shared `config.toml`; the shell follows `user.language` while it runs.
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Directory with per-app profiles, `<keymaps>/<instance>/`.
    #[arg(long)]
    pub profiles: Option<PathBuf>,
    /// Runtime file with the foreground Android package written by the daemon.
    #[arg(long)]
    pub foreground: Option<PathBuf>,
    /// Per-instance relative-pointer socket from bdroid-rootd.
    #[arg(long)]
    pub pointer_socket: Option<PathBuf>,
    /// Do not open the sidebar when the window starts; its key still toggles it.
    #[arg(long)]
    pub no_sidebar: bool,
    /// Side of the host window occupied by the sidebar.
    #[arg(long, value_enum, default_value_t = PanelPositionArg::Right)]
    pub panel_position: PanelPositionArg,
    /// Host key that toggles the sidebar, F1..F12.
    #[arg(long, default_value = "F10")]
    pub key_sidebar: String,
    /// Host key that toggles fullscreen, F1..F12.
    #[arg(long, default_value = "F11")]
    pub key_fullscreen: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ScaleArg {
    Stretch,
    Fit,
    Native,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum PanelPositionArg {
    Left,
    #[default]
    Right,
}
