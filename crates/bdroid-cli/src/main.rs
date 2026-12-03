// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid`: thin CLI over `bdroidd`. Each daemon-bound command is one JSON-RPC call.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::dbg_macro
    )
)]

mod adb;
mod admin;
mod apk;
mod aur;
mod bench;
mod bugreport;
mod cache;
mod config;
mod crash;
mod doctor;
mod gpu;
mod health;
mod images;
mod input;
mod instance;
mod keymap;
mod library;
mod logs;
mod preflight;
mod progress;
mod runtime;
mod schema;
mod setup;
mod trace;
mod translator;
mod uninstall;
mod update;

use bdroid_proto::{
    ArmTranslator, DisplayMode, ErrorKind, GpuMode, TranslatorChoice, WaydroidOptions, WindowScale,
};
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use std::process::ExitCode;

use crate::adb::{
    adb_connect, adb_op, adb_package, adb_pull, adb_push, adb_screenshot, adb_shell, adb_ui_dump,
};
use crate::admin::{AdminOutput, admin_args, admin_operation};
use crate::bench::run as run_bench;
use crate::bugreport::bugreport;
use crate::cache::{clean_cache, list_cache};
use crate::config::{ConfigCommand, run as run_config};
use crate::doctor::{daemon_status, doctor};
use crate::gpu::run as gpu_report;
use crate::images::{
    ImageDownloadOptions, ImageInstallOptions, ImageListOptions, download_image, install_image,
    list_images, use_image,
};
use crate::instance::{
    Bindings, CreateOptions, PrepareOptions, confirm_destructive, container_op, create_instance,
    delete_instance, ensure_instance, instance_info, list_instances, prepare_instance,
    reset_instance, session, wait_foreground,
};
use crate::keymap::{KeymapCommand, run as run_keymap};
use crate::library::library;
use crate::logs::{LogOptions, logs};
use crate::preflight::run as preflight;
use crate::runtime::{
    RuntimeListOptions, download_runtime, ensure_not_default, install_runtime, list_runtimes,
    rollback_runtime, runtime_patches, set_runtime_default, use_runtime,
};
use crate::trace::run as run_trace;
use crate::translator::{
    translator_download, translator_list, translator_remove, translator_use, translator_verify,
};

/// Print `value` as JSON or hand the human rendering to `text`.
pub(crate) fn emit<T: serde::Serialize>(
    json: bool,
    value: &T,
    text: impl FnOnce(),
) -> Result<(), serde_json::Error> {
    if json {
        println!("{}", serde_json::to_string_pretty(value)?);
    } else {
        text();
    }
    Ok(())
}

#[derive(Debug, Parser)]
#[command(name = "bdroid", version, about = "blackdroid control CLI")]
struct Cli {
    /// Daemon socket (default: $BDROID_SOCKET or the XDG runtime path).
    #[arg(long, global = true)]
    socket: Option<PathBuf>,
    /// Machine-readable output for readers.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
    /// Print commands, arguments and constraints as JSON.
    Schema,
    /// Collect local evidence for a bug report without the daemon.
    Bugreport {
        /// Directory to create; it must not exist yet.
        #[arg(long, value_name = "DIR", default_value = "bdroid-bugreport")]
        out: PathBuf,
    },
    /// Check the host and the daemon without changing anything.
    Doctor {
        /// Host-only preflight: check prerequisites, not the installed daemon.
        #[arg(long)]
        preflight: bool,
    },
    /// One-time privileged setup: allowlist, directories, systemd units and a matching runtime.
    Setup {
        /// Check the host without changing anything.
        #[arg(long, conflicts_with_all = ["dry_run", "install_deps", "force"])]
        check: bool,
        /// Print the changes setup would make without writing them.
        #[arg(long)]
        dry_run: bool,
        /// Legacy spelling of the default dependency install; kept for existing scripts.
        #[arg(long, hide = true)]
        install_deps: bool,
        /// Do not install distro packages; missing host tools must already be present.
        #[arg(long, conflicts_with_all = ["install_deps", "check"])]
        no_deps: bool,
        /// Re-apply host files even when preflight reports the host configured; used after a
        /// package upgrade so new units and the udev rule are installed.
        #[arg(long)]
        force: bool,
        /// Accept the AUR offer without a second prompt; install.sh asks once and passes this.
        #[arg(long, conflicts_with = "check")]
        yes: bool,
        /// Skip the AUR proposal for waydroid-nvidia on Arch hosts.
        #[arg(long)]
        no_wdn: bool,
        /// Skip runtime provisioning; images and runtimes stay explicit commands.
        #[arg(long, conflicts_with_all = ["runtime_family", "runtime"])]
        no_runtime: bool,
        /// Runtime family to install (default: detected from the GPU).
        #[arg(long, value_name = "FAMILY", conflicts_with = "runtime")]
        runtime_family: Option<setup::Family>,
        /// Exact catalog runtime id to install and make the default.
        #[arg(long, value_name = "ID")]
        runtime: Option<String>,
    },
    /// Remove installed components; keep runtimes, images, instances and user config.
    Uninstall {
        /// Remove only the launcher and its entries; keep the daemon, CLI and data.
        #[arg(long, conflicts_with = "purge")]
        launcher: bool,
        /// Remove the daemon, CLI, launcher and units; keep runtimes, images, instances and user config. This is the default.
        #[arg(long, conflicts_with_all = ["launcher", "purge"])]
        keep_data: bool,
        /// Also remove runtimes, images, instances, user cache, logs and config.
        #[arg(long)]
        purge: bool,
        /// Do not ask for confirmation before --purge removes instance data.
        #[arg(long, requires = "purge")]
        yes: bool,
    },
    /// Daemon information.
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
    /// Show or change global settings (user, host and runtime base).
    Config {
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },
    /// Create an instance through bdroidd and bdroid-rootd.
    Create {
        name: String,
        /// Display mode: shell, direct or headless; defaults to user.default_mode.
        #[arg(long, value_enum)]
        mode: Option<ModeArg>,
        #[arg(long, value_enum, default_value_t = ScaleArg::Fit)]
        scale: ScaleArg,
        /// Runtime bundle id; defaults to the user default, then rootd's bootstrap.
        #[arg(long)]
        runtime: Option<String>,
        /// ARM translator: auto (host policy), none, libndk or libhoudini.
        #[arg(long, value_enum, default_value_t = TranslatorChoiceArg::Auto)]
        translator: TranslatorChoiceArg,
        /// Image id to bind, or `auto` to follow the runtime manifest requirements.
        #[arg(long, value_name = "ID|auto")]
        image: Option<String>,
        /// Vendor image id; defaults to the system image.
        #[arg(long, value_name = "ID", requires = "image")]
        image_vendor: Option<String>,
        /// Print the resolved plan and stop before any change.
        #[arg(long)]
        dry_run: bool,
        /// Skip the single confirmation before downloads and privileged installs.
        #[arg(long)]
        yes: bool,
        /// Never touch the network; missing artifacts are an error.
        #[arg(long)]
        offline: bool,
        /// OTA/catalog base for automatic acquisition: an https:// mirror or file:// tree.
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
        /// cgroup memory cap, MiB.
        #[arg(long)]
        memory_limit: Option<u32>,
        /// Soft cgroup memory cap, MiB: reclaim/throttle above it, no OOM kill.
        #[arg(long)]
        memory_high: Option<u32>,
        /// cgroup CPU cap, whole cores.
        #[arg(long)]
        cpu_limit: Option<u32>,
        /// cgroup process/thread cap.
        #[arg(long)]
        pids_limit: Option<u32>,
        /// cgroup block I/O cap, MiB/s.
        #[arg(long)]
        io_limit: Option<u32>,
        /// Fixed guest display width.
        #[arg(long)]
        width: Option<u32>,
        /// Fixed guest display height.
        #[arg(long)]
        height: Option<u32>,
        /// Fixed guest display density (dpi).
        #[arg(long)]
        density: Option<u32>,
        /// Fixed guest refresh rate (Hz, 1-1000).
        #[arg(long)]
        refresh: Option<u32>,
        /// Fixed-size ext4 userdata image, MiB.
        #[arg(long)]
        data_size: Option<u32>,
        /// Absolute custom userdata path.
        #[arg(long)]
        user_data: Option<String>,
        /// Renderer: auto, mesa, nvidia-prolapse, glibc-shim or venus.
        #[arg(long, value_enum)]
        gpu_mode: Option<GpuArg>,
        /// Use the renderer's own GLES instead of ANGLE (nvidia-prolapse or glibc-shim only).
        #[arg(long, requires = "gpu_mode")]
        native_gl: bool,
        /// Do not start a host ADB server for this instance.
        #[arg(long)]
        no_adb: bool,
    },
    /// Re-run prepare for an existing instance (migration after a runtime/base update).
    Prepare {
        name: String,
        /// New display mode; omit to keep the current one.
        #[arg(long, value_enum)]
        mode: Option<ModeArg>,
        /// New window scale; omit to keep the current one.
        #[arg(long, value_enum)]
        scale: Option<ScaleArg>,
        /// Runtime bundle id; defaults to the user default, then rootd's bootstrap.
        #[arg(long)]
        runtime: Option<String>,
        /// Rebind the ARM translator; omit to keep the current one.
        #[arg(long, value_enum)]
        translator: Option<TranslatorChoiceArg>,
        /// Rebind the system image id; omit to keep the current one.
        #[arg(long, value_name = "ID")]
        image: Option<String>,
        /// Rebind the vendor image id; defaults to the system image.
        #[arg(long, value_name = "ID", requires = "image")]
        image_vendor: Option<String>,
        /// cgroup memory cap, MiB.
        #[arg(long)]
        memory_limit: Option<u32>,
        /// Soft cgroup memory cap, MiB: reclaim/throttle above it, no OOM kill.
        #[arg(long)]
        memory_high: Option<u32>,
        /// cgroup CPU cap, whole cores.
        #[arg(long)]
        cpu_limit: Option<u32>,
        /// cgroup process/thread cap.
        #[arg(long)]
        pids_limit: Option<u32>,
        /// cgroup block I/O cap, MiB/s.
        #[arg(long)]
        io_limit: Option<u32>,
        /// Fixed guest display width.
        #[arg(long)]
        width: Option<u32>,
        /// Fixed guest display height.
        #[arg(long)]
        height: Option<u32>,
        /// Fixed guest display density (dpi).
        #[arg(long)]
        density: Option<u32>,
        /// Fixed guest refresh rate (Hz, 1-1000).
        #[arg(long)]
        refresh: Option<u32>,
        /// Fixed-size ext4 userdata image, MiB.
        #[arg(long)]
        data_size: Option<u32>,
        /// Absolute custom userdata path.
        #[arg(long)]
        user_data: Option<String>,
        /// Renderer: auto, mesa, nvidia-prolapse, glibc-shim or venus.
        #[arg(long, value_enum)]
        gpu_mode: Option<GpuArg>,
        /// Use the renderer's own GLES instead of ANGLE (nvidia-prolapse or glibc-shim only).
        #[arg(long, requires = "gpu_mode")]
        native_gl: bool,
        /// Do not start a host ADB server for this instance.
        #[arg(long)]
        no_adb: bool,
    },
    /// Delete an instance: container, bridges, firewall rules, binderfs and the data dir.
    Delete {
        name: String,
        /// Stop a running container first.
        #[arg(long)]
        force: bool,
        /// Do not ask for confirmation; required when stdin is not a terminal.
        #[arg(long)]
        yes: bool,
    },
    /// Erase Android user data; the instance and its bindings stay.
    Reset {
        name: String,
        /// Reset the guest's user data (the only scope today).
        #[arg(long, required = true)]
        data: bool,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Low-level container operations.
    Container {
        #[command(subcommand)]
        command: ContainerCommand,
    },
    /// Boot the instance if needed, start its desktop session and connect ADB. The normal launch.
    Start { name: String },
    /// Wait until a package is in the foreground.
    Wait {
        name: String,
        #[arg(long, value_name = "PACKAGE")]
        foreground: String,
        #[arg(long, default_value_t = 60, value_name = "SECS")]
        timeout: u64,
    },
    /// Measure frame timing for the foreground app on a running instance.
    Bench {
        name: String,
        /// Package to measure; defaults to the shell's foreground package.
        #[arg(long, value_name = "PACKAGE")]
        package: Option<String>,
        /// Sampling length in seconds.
        #[arg(long, default_value_t = 10, value_name = "SECS")]
        seconds: u64,
    },
    /// Correlate frame stutters with the guest log.
    Trace {
        name: String,
        /// Package to measure; defaults to the shell's foreground package.
        #[arg(long, value_name = "PACKAGE")]
        package: Option<String>,
        /// Sampling length in seconds.
        #[arg(long, default_value_t = 10, value_name = "SECS")]
        seconds: u64,
    },
    /// Show the newest native tombstone or Java crash for an instance.
    Crash {
        name: String,
        /// Only report crashes for this package (subprocesses included).
        #[arg(long, value_name = "PACKAGE")]
        package: Option<String>,
    },
    /// Inspect an APK before installing it.
    Apk {
        #[command(subcommand)]
        command: ApkCommand,
    },
    /// Session health: processes, boot, IP, ADB, composer, audio and network.
    Health {
        name: String,
        /// Re-add rootd's missing per-bridge firewall rules; never touches foreign tables.
        #[arg(long)]
        repair: bool,
    },
    /// Send tap, swipe, text or key input to the guest.
    Input {
        #[command(subcommand)]
        command: input::InputAction,
    },
    /// Stop the container and close the instance window.
    Stop { name: String },
    /// Start or restart the desktop Waydroid session. Use `start` for the normal launch.
    Session { name: String },
    /// Per-instance ADB server and device commands; `start` connects it for you.
    Adb {
        #[command(subcommand)]
        command: AdbCommand,
    },
    /// ARM translator cache, selection and verification.
    Translator {
        #[command(subcommand)]
        command: TranslatorCommand,
    },
    /// Installed runtime bundles.
    Runtime {
        #[command(subcommand)]
        command: RuntimeCommand,
    },
    /// Installed image sets.
    Image {
        #[command(subcommand)]
        command: ImageCommand,
    },
    /// Downloaded artifacts waiting to be installed or bound.
    Cache {
        #[command(subcommand)]
        command: CacheCommand,
    },
    /// Per-instance keyboard/mouse to touch profiles.
    Keymap {
        #[command(subcommand)]
        command: KeymapCommand,
    },
    /// Every runtime, image and translator in one table.
    Library,
    /// Compare installed runtimes and images with the release catalog.
    Update {
        #[command(subcommand)]
        command: UpdateCommand,
    },
    /// Show the host GPU backends, their assets and the recommended renderer.
    Gpu {
        #[command(subcommand)]
        command: Option<GpuCommand>,
    },
    /// Print the tail of an instance or rootd log without the daemon.
    Logs {
        /// Instance name; omit with --rootd.
        name: Option<String>,
        /// Read the privileged service log (/var/lib/bdroid/logs/rootd.log).
        #[arg(long, conflicts_with_all = ["name", "shell"])]
        rootd: bool,
        /// Read the compositor log instead of the Android session log.
        #[arg(long)]
        shell: bool,
        /// Number of trailing lines, newest last.
        #[arg(long, default_value_t = 200)]
        lines: usize,
    },
    /// List instances from the daemon registry.
    Ls {
        /// Show runtime, image, translator, renderer and ADB bindings.
        #[arg(long)]
        wide: bool,
    },
    /// Show every binding of one instance.
    Info { name: String },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ModeArg {
    /// Compositor with a host window.
    Shell,
    /// The guest draws to the inherited host display; no compositor.
    Direct,
    /// Compositor without a host window; input is ADB-only.
    Headless,
}

#[derive(Debug, Subcommand)]
enum ApkCommand {
    /// Read package, version, launcher, native ABIs and the translation verdict.
    Inspect {
        /// APK file on the host.
        file: PathBuf,
        /// Instance whose ARM translator decides whether an ARM-only APK runs.
        #[arg(long, value_name = "NAME")]
        instance: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum UpdateCommand {
    /// Report newer catalog builds and the exact install commands; changes nothing.
    Check {
        /// Ignore the cached catalog index and fetch metadata again.
        #[arg(long)]
        refresh: bool,
        /// Catalog base: an https:// mirror or a local file:// tree.
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum GpuCommand {
    /// Stop the guests and switch the host-wide NVIDIA renderer mode.
    Switch {
        /// Renderer to activate for every NVIDIA instance.
        #[arg(value_enum)]
        mode: GpuSwitchArg,
        /// NVIDIA's own GLES (on) or ANGLE (off); nvidia-prolapse and glibc-shim only.
        #[arg(long, value_enum, value_name = "on|off")]
        native_gl: Option<GlArg>,
        /// Stop the running guests and switch without a prompt.
        #[arg(long)]
        yes: bool,
    },
    /// Ask Android which renderer it actually loaded and whether frames reach the host.
    Verify {
        /// Running instance with an active ADB server (`bdroid adb start NAME`).
        name: String,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum GpuSwitchArg {
    /// NVIDIA: our gated vendor image, ANGLE or native GL.
    NvidiaProlapse,
    /// NVIDIA: the host glibc shim over the installed driver.
    GlibcShim,
    /// Venus guest Mesa over the host render server.
    Venus,
}

impl GpuSwitchArg {
    fn resolve(self) -> GpuMode {
        match self {
            Self::NvidiaProlapse => GpuMode::NvidiaProlapse,
            Self::GlibcShim => GpuMode::GlibcShim,
            Self::Venus => GpuMode::Venus,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum GlArg {
    On,
    Off,
}

impl GlArg {
    fn on(self) -> bool {
        matches!(self, Self::On)
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum GpuArg {
    /// Pick from the host renderer: NVIDIA gets nvidia-prolapse, everyone else mesa.
    Auto,
    /// Stock Waydroid renderer on the host render node (AMD/Intel).
    Mesa,
    /// NVIDIA: our vendor image, ANGLE over the Rust RM.
    NvidiaProlapse,
    /// NVIDIA: the host glibc shim over the installed driver.
    GlibcShim,
    /// Venus guest Mesa over the host render server.
    Venus,
}

impl GpuArg {
    /// `auto` is resolved once, here, and the concrete renderer is what gets stored.
    fn resolve(self) -> Result<GpuMode, String> {
        match self {
            Self::Auto => crate::gpu::default_mode(),
            Self::Mesa => Ok(GpuMode::Mesa),
            Self::NvidiaProlapse => Ok(GpuMode::NvidiaProlapse),
            Self::GlibcShim => Ok(GpuMode::GlibcShim),
            Self::Venus => Ok(GpuMode::Venus),
        }
    }
}

fn resolve_gpu_mode(arg: Option<GpuArg>) -> Result<Option<GpuMode>, std::io::Error> {
    arg.map(GpuArg::resolve)
        .transpose()
        .map_err(std::io::Error::other)
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ScaleArg {
    Stretch,
    Fit,
    Native,
}

impl From<ModeArg> for DisplayMode {
    fn from(value: ModeArg) -> Self {
        match value {
            ModeArg::Shell => Self::Shell,
            ModeArg::Direct => Self::Direct,
            ModeArg::Headless => Self::Headless,
        }
    }
}

impl From<ScaleArg> for WindowScale {
    fn from(value: ScaleArg) -> Self {
        match value {
            ScaleArg::Stretch => Self::Stretch,
            ScaleArg::Fit => Self::Fit,
            ScaleArg::Native => Self::Native,
        }
    }
}

#[derive(Debug, Subcommand)]
enum ContainerCommand {
    /// Start only the container supervisor; it does not boot Android or connect ADB. Use `start`.
    Start { name: String },
}

#[derive(Debug, Subcommand)]
enum AdbCommand {
    /// Start the per-instance ADB server on its host port.
    Start { name: String },
    /// Stop the per-instance ADB server.
    Stop { name: String },
    /// Connect the per-instance server to the guest.
    Connect { name: String },
    /// Install an APK into the guest.
    Install {
        name: String,
        apk: String,
        /// Exit with the guest status when the install fails.
        #[arg(long)]
        exit_code: bool,
    },
    /// Uninstall a package from the guest.
    Uninstall {
        name: String,
        package: String,
        /// Exit with the guest status when uninstall fails.
        #[arg(long)]
        exit_code: bool,
    },
    /// Copy a guest file to an absolute host path.
    Pull {
        name: String,
        remote: String,
        local: PathBuf,
    },
    /// Copy an absolute host file to the guest.
    Push {
        name: String,
        local: PathBuf,
        remote: String,
    },
    /// Capture the guest framebuffer to a host PNG.
    Screenshot {
        name: String,
        /// Host path; defaults to ./screenshot-<name>.png.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Dump the UI hierarchy to a host XML file.
    UiDump {
        name: String,
        /// Host path; defaults to ./ui-<name>.xml.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Run a shell command in the guest.
    Shell {
        name: String,
        /// Exit with the guest command's status instead of 0 on a successful call.
        #[arg(long)]
        exit_code: bool,
        /// Host-side bound in seconds (1–3600).
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
enum TranslatorCommand {
    /// List known translators, their cache state and the instances using them.
    List,
    /// Download and verify a translator into the local cache; no instance changes.
    Download {
        #[arg(value_enum)]
        translator: TranslatorArg,
    },
    /// Apply a cached translator to an instance; `auto` resolves once on the host.
    #[command(alias = "install")]
    Use {
        name: String,
        #[arg(value_enum)]
        translator: TranslatorChoiceArg,
        /// Local extracted translator payload under ~/.local/share/bdroid/cache/translators.
        #[arg(long)]
        source: Option<PathBuf>,
    },
    /// Remove the translator binding from an instance; the cache is untouched.
    Remove { name: String },
    /// Check that a running instance reports the ARM ABIs for its translator.
    Verify { name: String },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TranslatorArg {
    Libndk,
    Libhoudini,
}

impl From<TranslatorArg> for ArmTranslator {
    fn from(value: TranslatorArg) -> Self {
        match value {
            TranslatorArg::Libndk => Self::Libndk,
            TranslatorArg::Libhoudini => Self::Libhoudini,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TranslatorChoiceArg {
    /// Intel x86_64 uses libhoudini, other x86_64 hosts use libndk, ARM needs none.
    Auto,
    None,
    Libndk,
    Libhoudini,
}

impl From<TranslatorChoiceArg> for TranslatorChoice {
    fn from(value: TranslatorChoiceArg) -> Self {
        match value {
            TranslatorChoiceArg::Auto => Self::Auto,
            TranslatorChoiceArg::None => Self::None,
            TranslatorChoiceArg::Libndk => Self::Libndk,
            TranslatorChoiceArg::Libhoudini => Self::Libhoudini,
        }
    }
}

#[derive(Debug, Subcommand)]
enum ImageCommand {
    List {
        #[arg(long, help = "Show only installed images; no network")]
        installed: bool,
        /// Re-read the OTA metadata instead of using the cached catalog.
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        android_version: Option<String>,
        #[arg(long)]
        variant: Option<String>,
        #[arg(long)]
        arch: Option<String>,
        /// OTA base: an https:// mirror or a local file:// tree.
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
    },
    /// Download an image into the local cache; does not install it.
    Download {
        /// Catalog id from `bdroid image list`.
        id: Option<String>,
        /// Download a bundle from a URL into the local cache.
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// Resolve the latest official images by type instead of id.
        #[arg(long)]
        official: bool,
        #[arg(long)]
        android_version: Option<String>,
        #[arg(long, default_value = "vanilla")]
        variant: String,
        #[arg(long, default_value = "MAINLINE")]
        vendor: String,
        #[arg(long)]
        arch: Option<String>,
        /// OTA base: an https:// mirror or a local file:// tree.
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
    },
    /// Install a cached id or a local bundle directory into /var/lib/bdroid.
    Install {
        /// Cached image id (see `bdroid image list`) or a bundle directory.
        target: Option<String>,
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// Download the latest official images, then install them.
        #[arg(long)]
        official: bool,
        #[arg(long)]
        android_version: Option<String>,
        #[arg(long, default_value = "vanilla")]
        variant: String,
        #[arg(long, default_value = "MAINLINE")]
        vendor: String,
        #[arg(long)]
        arch: Option<String>,
        /// OTA base: an https:// mirror or a local file:// tree.
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
    },
    Remove {
        id: String,
    },
    Use {
        name: String,
        system: String,
        #[arg(long)]
        vendor: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum CacheCommand {
    /// List downloaded runtimes, images and translators (local only).
    List,
    /// Remove interrupted transfers, or complete payloads with --all.
    Clean {
        /// Restrict to one artifact kind.
        #[arg(long, value_parser = ["image", "runtime", "translator"])]
        kind: Option<String>,
        /// Remove one cached id.
        #[arg(long)]
        id: Option<String>,
        /// Remove complete payloads too; without it only partial transfers go.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Debug, Subcommand)]
enum RuntimeCommand {
    /// Installed and downloaded runtimes, plus the release catalog.
    List {
        /// Ignore the cached catalog index and fetch runtimes.toml again.
        #[arg(long)]
        refresh: bool,
        /// Show only catalog entries.
        #[arg(long, conflicts_with = "installed")]
        available: bool,
        /// Show only runtimes present on this host (no catalog, no network).
        #[arg(long, conflicts_with = "refresh")]
        installed: bool,
        /// Release base: the public catalog (default), an https:// mirror, or a local file:// tree.
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
    },
    /// Show the recorded base, patch set, tree and feature versions of a runtime.
    Patches {
        id: String,
    },
    /// Fetch a catalog runtime into the user cache; does not install it.
    Download {
        id: String,
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
    },
    /// Install a downloaded id or a local bundle directory.
    Install {
        /// Cached runtime id (see `bdroid runtime list`) or a bundle directory.
        target: String,
    },
    Remove {
        id: String,
    },
    Use {
        name: String,
        runtime: String,
    },
    Rollback {
        name: String,
    },
    /// Choose the runtime used when an instance is created without `--runtime`.
    Default {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
enum DaemonCommand {
    /// Show the daemon version and instance count.
    Status,
}

#[derive(Debug, Clone)]
pub(crate) struct Failure {
    message: String,
    hint: Option<String>,
    kind: Option<ErrorKind>,
}

impl Failure {
    pub(crate) fn local(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            hint: None,
            kind: Some(kind),
        }
    }

    fn from_error(error: &(dyn std::error::Error + 'static)) -> Self {
        if let Some(failure) = error.downcast_ref::<Failure>() {
            return failure.clone();
        }
        match error.downcast_ref::<bdroid_client::ClientError>() {
            Some(bdroid_client::ClientError::Rpc(rpc)) => Self {
                message: rpc.message.clone(),
                hint: rpc.hint.clone(),
                kind: Some(rpc.data.kind),
            },
            Some(bdroid_client::ClientError::Io(io)) => Self {
                message: format!("bdroid daemon is not reachable: {io}"),
                hint: Some("run `bdroid doctor`; start bdroidd.service".to_owned()),
                kind: Some(ErrorKind::DaemonUnavailable),
            },
            _ => Self::local(ErrorKind::Internal, error.to_string()),
        }
    }

    /// Exit codes from docs/plan/ux.md: 0 ok, 1 operational, 2 usage, 3 refused, 130 interrupt.
    fn exit_code(&self) -> u8 {
        self.kind.map_or(1, exit_code)
    }
}

/// The CLI exit code for one stable error kind (docs/plan/ux.md).
pub(crate) fn exit_code(kind: ErrorKind) -> u8 {
    match kind {
        ErrorKind::InvalidParams => 2,
        ErrorKind::Precondition | ErrorKind::State | ErrorKind::Exists | ErrorKind::AuthDenied => 3,
        ErrorKind::Cancelled => 130,
        _ => 1,
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

/// Boxed local errors: validation is usage (2), a refused precondition 3, a declined prompt 130.
pub(crate) fn invalid(message: impl Into<String>) -> Box<dyn std::error::Error> {
    Box::new(Failure::local(ErrorKind::InvalidParams, message))
}
pub(crate) fn refused(message: impl Into<String>) -> Box<dyn std::error::Error> {
    Box::new(Failure::local(ErrorKind::Precondition, message))
}
pub(crate) fn exists(message: impl Into<String>) -> Box<dyn std::error::Error> {
    Box::new(Failure::local(ErrorKind::Exists, message))
}
pub(crate) fn cancelled(message: impl Into<String>) -> Box<dyn std::error::Error> {
    Box::new(Failure::local(ErrorKind::Cancelled, message))
}

fn failure_json(failure: &Failure, code: u8) -> serde_json::Value {
    serde_json::json!({
        "message": &failure.message,
        "hint": &failure.hint,
        "kind": failure.kind.map(ErrorKind::as_str),
        "exit_code": code,
    })
}

fn print_json_failure(failure: &Failure, code: u8) {
    match serde_json::to_string(&failure_json(failure, code)) {
        Ok(text) => println!("{text}"),
        Err(_) => eprintln!("bdroid: {}", failure.message),
    }
}

// SAFETY: restoring the default SIGPIPE disposition has no failure mode and touches no
// memory; it only stops Rust's ignored-signal panic when a pipe reader exits.
#[allow(unsafe_code)]
fn restore_sigpipe() {
    let _ = unsafe {
        nix::sys::signal::signal(
            nix::sys::signal::Signal::SIGPIPE,
            nix::sys::signal::SigHandler::SigDfl,
        )
    };
}

fn main() -> ExitCode {
    // Rust ignores SIGPIPE, so a closed stdout turns the next `println!` into a panic.
    // Restore the default so `bdroid ... | head` exits quietly like other Unix tools.
    restore_sigpipe();
    // `--json` is global, but a usage error may stop clap before it is parsed.
    let args: Vec<String> = std::env::args().collect();
    let json = args.iter().any(|arg| arg == "--json");
    let cli = match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(error) => {
            if !error.use_stderr() {
                // `--json` turns help into the machine-readable schema, so an agent that
                // guesses `--help --json` gets the same contract as `bdroid schema`.
                if json
                    && matches!(
                        error.kind(),
                        clap::error::ErrorKind::DisplayHelp
                            | clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
                    )
                {
                    return match schema::print() {
                        Ok(code) => code,
                        Err(error) => {
                            eprintln!("bdroid: {error}");
                            ExitCode::FAILURE
                        }
                    };
                }
                let _ = error.print();
                return ExitCode::SUCCESS;
            }
            let failure = Failure {
                message: error.to_string(),
                hint: None,
                kind: Some(ErrorKind::InvalidParams),
            };
            if json {
                print_json_failure(&failure, 2);
            } else {
                let _ = error.print();
            }
            return ExitCode::from(2);
        }
    };
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            let failure = Failure::from_error(error.as_ref());
            let code = failure.exit_code();
            if json {
                print_json_failure(&failure, code);
            } else {
                eprintln!("bdroid: {}", failure.message);
                if let Some(hint) = failure.hint {
                    eprintln!("hint: {hint}");
                }
            }
            ExitCode::from(code)
        }
    }
}

/// Desktop environments keep a per-user application-menu cache; a new desktop entry stays invisible
/// until it is rebuilt. Others read `/usr/share/applications` directly.
fn refresh_menu_cache() {
    let _ = std::process::Command::new("kbuildsycoca6")
        .arg("--noincremental")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// The privileged setup pass is only needed to install packages or configure an
/// incomplete host; a fully configured host must not trigger another pkexec prompt unless
/// the caller forces it after a package upgrade.
fn setup_needs_admin(dry_run: bool, missing: &[&str], configured: bool, force: bool) -> bool {
    // install.sh runs the privileged pass itself and starts the user pass with this set; a
    // second pkexec from that runuser session cannot authenticate (no logind session).
    if std::env::var_os("BDROID_SETUP_ADMIN_DONE").is_some() {
        return false;
    }
    dry_run || force || !missing.is_empty() || !configured
}

fn run(cli: Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let socket = cli.socket.unwrap_or_else(bdroid_core::socket_path);
    match cli.command {
        CliCommand::Schema => schema::print(),
        CliCommand::Bugreport { out } => bugreport(&out, cli.json),
        CliCommand::Doctor {
            preflight: host_only,
        } => {
            if host_only {
                preflight(cli.json, None)
            } else {
                doctor(&socket, cli.json)
            }
        }
        CliCommand::Setup {
            check,
            dry_run,
            install_deps: _,
            no_deps,
            force,
            yes,
            no_wdn,
            no_runtime,
            runtime_family,
            runtime,
        } => {
            if check {
                preflight(cli.json, runtime_family)
            } else {
                // Setup exists to make the host work: missing distro packages are part of it
                // unless the caller explicitly asks for a package-only pass.
                let install_deps = !no_deps;
                let dependencies = if install_deps {
                    preflight::missing_dependency_keys()
                } else {
                    Vec::new()
                };
                if !cli.json && install_deps {
                    if dependencies.is_empty() {
                        println!("dependencies: all required host tools are present");
                    } else {
                        println!("dependencies: installing {}", dependencies.join(", "));
                    }
                }
                let setup_flag = if dry_run { "--dry-run" } else { "--quiet-next" };
                let mut args = vec!["setup".to_owned(), setup_flag.to_owned()];
                for key in &dependencies {
                    args.push("--dep".to_owned());
                    args.push((*key).to_owned());
                }
                let args = args.iter().map(String::as_str).collect::<Vec<_>>();
                let configured = preflight::ok(runtime_family);
                let status = if setup_needs_admin(dry_run, &dependencies, configured, force) {
                    admin_args(&args, AdminOutput::from_json(cli.json))?
                } else {
                    if !cli.json {
                        println!("setup: host is already configured; no privileged step needed");
                    }
                    ExitCode::SUCCESS
                };
                if dry_run {
                    setup::plan(no_runtime, runtime_family, runtime.as_deref(), cli.json);
                    Ok(status)
                } else {
                    refresh_menu_cache();
                    if install_deps {
                        let nvidia = matches!(runtime_family, Some(setup::Family::Nvidia))
                            || (runtime_family.is_none()
                                && matches!(
                                    setup::detected_family(),
                                    Some(bdroid_proto::RuntimeFamily::Nvidia)
                                ));
                        aur::offer(!no_wdn, nvidia, cli.json, yes);
                    }
                    if no_runtime {
                        setup::next_steps(cli.json);
                        Ok(status)
                    } else {
                        setup::provision(&socket, runtime_family, runtime.as_deref(), cli.json)
                    }
                }
            }
        }
        CliCommand::Uninstall {
            launcher,
            purge,
            yes,
            ..
        } => {
            if launcher {
                let status = admin_args(
                    &["uninstall", "--launcher"],
                    AdminOutput::from_json(cli.json),
                )?;
                uninstall::finish(false, cli.json);
                refresh_menu_cache();
                return Ok(status);
            }
            if purge {
                confirm_destructive(
                    cli.json,
                    yes,
                    "purge runtimes, images, instances and the user cache",
                )?;
            }
            if let Ok(mut client) = bdroid_client::Client::connect(&socket)
                && let Ok(list) = client.list_instances()
            {
                for instance in list.instances {
                    if instance.state != bdroid_proto::InstanceState::Stopped {
                        let _ = client.stop_container(&instance.id);
                    }
                }
            }
            uninstall::stop_daemon();
            let status = if purge {
                admin_args(&["uninstall", "--purge"], AdminOutput::from_json(cli.json))?
            } else {
                admin_args(&["uninstall"], AdminOutput::from_json(cli.json))?
            };
            uninstall::finish(purge, cli.json);
            refresh_menu_cache();
            Ok(status)
        }
        CliCommand::Daemon {
            command: DaemonCommand::Status,
        } => daemon_status(&socket, cli.json),
        CliCommand::Create {
            name,
            mode,
            scale,
            runtime,
            translator,
            image,
            image_vendor,
            dry_run,
            yes,
            offline,
            base_url,
            memory_limit,
            memory_high,
            cpu_limit,
            pids_limit,
            io_limit,
            width,
            height,
            density,
            refresh,
            data_size,
            user_data,
            gpu_mode,
            native_gl,
            no_adb,
        } => {
            let gpu_mode = resolve_gpu_mode(gpu_mode)?;
            create_instance(
                &socket,
                CreateOptions {
                    name: &name,
                    mode: mode.map(Into::into),
                    scale: scale.into(),
                    bindings: Bindings {
                        runtime,
                        translator: Some(translator.into()),
                        image,
                        image_vendor,
                    },
                    waydroid: &WaydroidOptions {
                        memory_limit_mib: memory_limit,
                        memory_high_mib: memory_high,
                        cpu_limit,
                        pids_limit,
                        io_limit_mib: io_limit,
                        width,
                        height,
                        lcd_density: density,
                        refresh_hz: refresh,
                        data_size_mib: data_size,
                        user_data,
                        gpu_mode,
                        native_gl: native_gl.then_some(true),
                        adb: no_adb.then_some(false),
                    },
                    dry_run,
                    yes,
                    offline,
                    base_url,
                },
                cli.json,
            )
        }
        CliCommand::Prepare {
            name,
            mode,
            scale,
            runtime,
            translator,
            image,
            image_vendor,
            memory_limit,
            memory_high,
            cpu_limit,
            pids_limit,
            io_limit,
            width,
            height,
            density,
            refresh,
            data_size,
            user_data,
            gpu_mode,
            native_gl,
            no_adb,
        } => {
            let gpu_mode = resolve_gpu_mode(gpu_mode)?;
            prepare_instance(
                &socket,
                PrepareOptions {
                    name: &name,
                    mode: mode.map(Into::into),
                    scale: scale.map(Into::into),
                    bindings: Bindings {
                        runtime,
                        translator: translator.map(Into::into),
                        image,
                        image_vendor,
                    },
                    waydroid: &WaydroidOptions {
                        memory_limit_mib: memory_limit,
                        memory_high_mib: memory_high,
                        cpu_limit,
                        pids_limit,
                        io_limit_mib: io_limit,
                        width,
                        height,
                        lcd_density: density,
                        refresh_hz: refresh,
                        data_size_mib: data_size,
                        user_data,
                        gpu_mode,
                        native_gl: native_gl.then_some(true),
                        adb: no_adb.then_some(false),
                    },
                },
                cli.json,
            )
        }
        CliCommand::Config { command } => run_config(command, cli.json),
        CliCommand::Delete { name, force, yes } => {
            delete_instance(&socket, &name, force, yes, cli.json)
        }
        CliCommand::Reset { name, data: _, yes } => reset_instance(&socket, &name, yes, cli.json),
        CliCommand::Container {
            command: ContainerCommand::Start { name },
        } => container_op(&socket, &name, true, cli.json),
        CliCommand::Start { name } => ensure_instance(&socket, &name, cli.json),
        CliCommand::Wait {
            name,
            foreground,
            timeout,
        } => wait_foreground(&socket, &name, &foreground, timeout, cli.json),
        CliCommand::Bench {
            name,
            package,
            seconds,
        } => run_bench(&socket, &name, package.as_deref(), seconds, cli.json),
        CliCommand::Trace {
            name,
            package,
            seconds,
        } => run_trace(&socket, &name, package.as_deref(), seconds, cli.json),
        CliCommand::Crash { name, package } => {
            crash::run(&socket, &name, package.as_deref(), cli.json)
        }
        CliCommand::Apk {
            command: ApkCommand::Inspect { file, instance },
        } => apk::run(&file, instance.as_deref(), cli.json),
        CliCommand::Health { name, repair } => health::run(&socket, &name, cli.json, repair),
        CliCommand::Input { command } => input::run(&socket, command, cli.json),
        CliCommand::Stop { name } => container_op(&socket, &name, false, cli.json),
        CliCommand::Session { name } => session(&socket, &name, cli.json),
        CliCommand::Adb {
            command: AdbCommand::Start { name },
        } => adb_op(&socket, &name, true, cli.json),
        CliCommand::Adb {
            command: AdbCommand::Stop { name },
        } => adb_op(&socket, &name, false, cli.json),
        CliCommand::Adb {
            command: AdbCommand::Connect { name },
        } => adb_connect(&socket, &name, cli.json),
        CliCommand::Adb {
            command:
                AdbCommand::Install {
                    name,
                    apk,
                    exit_code,
                },
        } => adb_package(&socket, &name, &apk, true, cli.json, exit_code),
        CliCommand::Adb {
            command:
                AdbCommand::Uninstall {
                    name,
                    package,
                    exit_code,
                },
        } => adb_package(&socket, &name, &package, false, cli.json, exit_code),
        CliCommand::Adb {
            command:
                AdbCommand::Pull {
                    name,
                    remote,
                    local,
                },
        } => adb_pull(&socket, &name, &remote, &local, cli.json),
        CliCommand::Adb {
            command:
                AdbCommand::Push {
                    name,
                    local,
                    remote,
                },
        } => adb_push(&socket, &name, &local, &remote, cli.json),
        CliCommand::Adb {
            command: AdbCommand::Screenshot { name, out },
        } => adb_screenshot(&socket, &name, out.as_deref(), cli.json),
        CliCommand::Adb {
            command: AdbCommand::UiDump { name, out },
        } => adb_ui_dump(&socket, &name, out.as_deref(), cli.json),
        CliCommand::Adb {
            command:
                AdbCommand::Shell {
                    name,
                    exit_code,
                    timeout,
                    args,
                },
        } => adb_shell(&socket, &name, args, timeout, cli.json, exit_code),
        CliCommand::Translator {
            command: TranslatorCommand::List,
        } => translator_list(&socket, cli.json),
        CliCommand::Translator {
            command: TranslatorCommand::Download { translator },
        } => translator_download(&socket, translator.into(), cli.json),
        CliCommand::Translator {
            command:
                TranslatorCommand::Use {
                    name,
                    translator,
                    source,
                },
        } => translator_use(&socket, &name, translator.into(), source, cli.json),
        CliCommand::Translator {
            command: TranslatorCommand::Remove { name },
        } => translator_remove(&socket, &name, cli.json),
        CliCommand::Translator {
            command: TranslatorCommand::Verify { name },
        } => translator_verify(&socket, &name, cli.json),
        CliCommand::Runtime {
            command:
                RuntimeCommand::List {
                    refresh,
                    available,
                    installed,
                    base_url,
                },
        } => list_runtimes(
            &socket,
            RuntimeListOptions {
                refresh,
                available,
                installed,
                base_url,
            },
            cli.json,
        ),
        CliCommand::Runtime {
            command: RuntimeCommand::Patches { id },
        } => runtime_patches(&socket, &id, cli.json),
        CliCommand::Runtime {
            command: RuntimeCommand::Download { id, base_url },
        } => download_runtime(&socket, &id, base_url, cli.json),
        CliCommand::Runtime {
            command: RuntimeCommand::Install { target },
        } => install_runtime(&target, cli.json),
        CliCommand::Runtime {
            command: RuntimeCommand::Remove { id },
        } => {
            let config = bdroid_core::load_user_config(&bdroid_core::config_path())?;
            ensure_not_default(&id, &config)?;
            admin_operation("runtime.remove", &id, AdminOutput::from_json(cli.json))
        }
        CliCommand::Runtime {
            command: RuntimeCommand::Use { name, runtime },
        } => use_runtime(&socket, &name, &runtime, cli.json),
        CliCommand::Runtime {
            command: RuntimeCommand::Rollback { name },
        } => rollback_runtime(&socket, &name, cli.json),
        CliCommand::Runtime {
            command: RuntimeCommand::Default { id },
        } => set_runtime_default(&socket, &id, cli.json),
        CliCommand::Image {
            command:
                ImageCommand::List {
                    installed,
                    refresh,
                    android_version,
                    variant,
                    arch,
                    base_url,
                },
        } => list_images(
            &socket,
            ImageListOptions {
                installed,
                refresh,
                android_version,
                variant,
                arch,
                base_url,
            },
            cli.json,
        ),
        CliCommand::Image {
            command:
                ImageCommand::Download {
                    id,
                    url,
                    official,
                    android_version,
                    variant,
                    vendor,
                    arch,
                    base_url,
                },
        } => download_image(
            &socket,
            ImageDownloadOptions {
                id,
                url,
                official,
                android_version,
                variant,
                vendor,
                arch,
                base_url,
            },
            cli.json,
        ),
        CliCommand::Image {
            command:
                ImageCommand::Install {
                    target,
                    url,
                    official,
                    android_version,
                    variant,
                    vendor,
                    arch,
                    base_url,
                },
        } => install_image(
            &socket,
            ImageInstallOptions {
                target,
                url,
                official,
                android_version,
                variant,
                vendor,
                arch,
                base_url,
            },
            cli.json,
        ),
        CliCommand::Image {
            command: ImageCommand::Remove { id },
        } => admin_operation("image.remove", &id, AdminOutput::from_json(cli.json)),
        CliCommand::Image {
            command:
                ImageCommand::Use {
                    name,
                    system,
                    vendor,
                },
        } => use_image(&socket, &name, &system, vendor, cli.json),
        CliCommand::Cache {
            command: CacheCommand::List,
        } => list_cache(&socket, cli.json),
        CliCommand::Cache {
            command: CacheCommand::Clean { kind, id, all },
        } => clean_cache(&socket, kind.as_deref(), id, all, cli.json),
        CliCommand::Keymap { command } => run_keymap(command, cli.json),
        CliCommand::Library => library(&socket, cli.json),
        CliCommand::Update {
            command: UpdateCommand::Check { refresh, base_url },
        } => update::check(&socket, refresh, base_url, cli.json),
        CliCommand::Gpu { command } => match command {
            None => gpu_report(cli.json),
            Some(GpuCommand::Switch {
                mode,
                native_gl,
                yes,
            }) => crate::gpu::switch(
                &socket,
                mode.resolve(),
                native_gl.map(GlArg::on),
                yes,
                cli.json,
            ),
            Some(GpuCommand::Verify { name }) => crate::gpu::verify(&socket, &name, cli.json),
        },
        CliCommand::Logs {
            name,
            rootd,
            shell,
            lines,
        } => logs(
            LogOptions {
                name,
                rootd,
                shell,
                lines,
            },
            cli.json,
        ),
        CliCommand::Ls { wide } => list_instances(&socket, wide, cli.json),
        CliCommand::Info { name } => instance_info(&socket, &name, cli.json),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_accepts_setup_check() {
        let cli = Cli::try_parse_from(["bdroid", "setup", "--check"]).unwrap();
        assert!(matches!(
            cli.command,
            CliCommand::Setup {
                check: true,
                dry_run: false,
                ..
            }
        ));
    }

    #[test]
    fn parser_accepts_setup_dry_run() {
        let cli = Cli::try_parse_from(["bdroid", "setup", "--dry-run"]).unwrap();
        assert!(matches!(
            cli.command,
            CliCommand::Setup {
                check: false,
                dry_run: true,
                ..
            }
        ));
    }

    #[test]
    fn parser_accepts_setup_with_dependencies() {
        let cli =
            Cli::try_parse_from(["bdroid", "setup", "--install-deps", "--no-runtime"]).unwrap();
        assert!(matches!(
            cli.command,
            CliCommand::Setup {
                install_deps: true,
                no_runtime: true,
                ..
            }
        ));
        assert!(Cli::try_parse_from(["bdroid", "setup", "--check", "--install-deps"]).is_err());
        assert!(Cli::try_parse_from(["bdroid", "setup", "--check", "--force"]).is_err());
    }

    #[test]
    fn parser_accepts_setup_package_opt_out_and_yes() {
        let cli = Cli::try_parse_from(["bdroid", "setup", "--no-deps", "--yes"]).unwrap();
        assert!(matches!(
            cli.command,
            CliCommand::Setup {
                no_deps: true,
                yes: true,
                ..
            }
        ));
        assert!(Cli::try_parse_from(["bdroid", "setup", "--no-deps", "--install-deps"]).is_err());
        assert!(Cli::try_parse_from(["bdroid", "setup", "--check", "--no-deps"]).is_err());
        assert!(Cli::try_parse_from(["bdroid", "setup", "--check", "--yes"]).is_err());
    }

    #[test]
    fn parser_accepts_setup_force() {
        let cli = Cli::try_parse_from(["bdroid", "setup", "--install-deps", "--force"]).unwrap();
        assert!(matches!(cli.command, CliCommand::Setup { force: true, .. }));
    }

    #[test]
    fn parser_accepts_setup_runtime_selection() {
        let cli = Cli::try_parse_from(["bdroid", "setup", "--runtime-family", "nvidia"]).unwrap();
        assert!(matches!(
            cli.command,
            CliCommand::Setup {
                runtime_family: Some(setup::Family::Nvidia),
                ..
            }
        ));
        let cli =
            Cli::try_parse_from(["bdroid", "setup", "--runtime", "blackdroid-mesa-0.1.0"]).unwrap();
        assert!(matches!(
            cli.command,
            CliCommand::Setup {
                runtime: Some(id),
                ..
            } if id == "blackdroid-mesa-0.1.0"
        ));
        assert!(
            Cli::try_parse_from([
                "bdroid",
                "setup",
                "--no-runtime",
                "--runtime-family",
                "mesa"
            ])
            .is_err()
        );
    }

    #[test]
    fn setup_prompts_for_admin_only_when_work_remains() {
        assert!(!setup_needs_admin(false, &[], true, false));
        assert!(setup_needs_admin(false, &["adb"], true, false));
        assert!(setup_needs_admin(false, &[], false, false));
        assert!(setup_needs_admin(true, &[], true, false));
        assert!(setup_needs_admin(false, &[], true, true));
    }

    #[test]
    fn parser_accepts_doctor_preflight() {
        let cli = Cli::try_parse_from(["bdroid", "doctor", "--preflight"]).unwrap();
        assert!(matches!(
            cli.command,
            CliCommand::Doctor { preflight: true }
        ));
    }

    #[test]
    fn parser_accepts_a_global_socket() {
        let cli = Cli::try_parse_from(["bdroid", "--socket", "/tmp/x", "ls"]).unwrap();
        assert_eq!(cli.socket, Some(PathBuf::from("/tmp/x")));
        assert!(matches!(cli.command, CliCommand::Ls { wide: false }));
    }

    #[test]
    fn parser_accepts_container_start() {
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "container", "start", "gaming"])
                .unwrap()
                .command,
            CliCommand::Container {
                command: ContainerCommand::Start { .. }
            }
        ));
    }

    #[test]
    fn parser_accepts_wide_listing_and_instance_info() {
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "ls", "--wide"])
                .unwrap()
                .command,
            CliCommand::Ls { wide: true }
        ));
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "info", "gaming"])
                .unwrap()
                .command,
            CliCommand::Info { .. }
        ));
    }

    #[test]
    fn parser_accepts_log_tails_and_rejects_mixed_sources() {
        match Cli::try_parse_from(["bdroid", "logs", "gaming", "--shell", "--lines", "20"])
            .unwrap()
            .command
        {
            CliCommand::Logs {
                name,
                rootd,
                shell,
                lines,
            } => {
                assert_eq!(name.as_deref(), Some("gaming"));
                assert!(!rootd);
                assert!(shell);
                assert_eq!(lines, 20);
            }
            _ => panic!("expected logs"),
        }
        assert!(Cli::try_parse_from(["bdroid", "logs", "--rootd", "--shell"]).is_err());
    }

    #[test]
    fn parser_defaults_the_bugreport_directory() {
        match Cli::try_parse_from(["bdroid", "bugreport"])
            .unwrap()
            .command
        {
            CliCommand::Bugreport { out } => {
                assert_eq!(out, std::path::Path::new("bdroid-bugreport"));
            }
            _ => panic!("expected bugreport"),
        }
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "bugreport", "--out", "/tmp/report"])
                .unwrap()
                .command,
            CliCommand::Bugreport { .. }
        ));
    }

    #[test]
    fn parser_accepts_create_acquisition_flags() {
        match Cli::try_parse_from([
            "bdroid",
            "create",
            "gaming",
            "--image",
            "auto",
            "--translator",
            "auto",
            "--dry-run",
            "--offline",
        ])
        .unwrap()
        .command
        {
            CliCommand::Create {
                image,
                dry_run,
                offline,
                ..
            } => {
                assert_eq!(image.as_deref(), Some("auto"));
                assert!(dry_run);
                assert!(offline);
            }
            _ => panic!("expected create"),
        }
    }

    #[test]
    fn parser_accepts_cache_commands() {
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "cache", "list"])
                .unwrap()
                .command,
            CliCommand::Cache {
                command: CacheCommand::List
            }
        ));
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "cache", "clean", "--kind", "image", "--all"])
                .unwrap()
                .command,
            CliCommand::Cache {
                command: CacheCommand::Clean { all: true, .. }
            }
        ));
    }

    #[test]
    fn parser_names_runtime_library_and_cache_commands() {
        assert!(matches!(
            Cli::try_parse_from([
                "bdroid",
                "runtime",
                "download",
                "runtime-a",
                "--base-url",
                "file:///tmp/catalog",
            ])
            .unwrap()
            .command,
            CliCommand::Runtime {
                command: RuntimeCommand::Download { id, base_url }
            } if id == "runtime-a" && base_url.as_deref() == Some("file:///tmp/catalog")
        ));
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "runtime", "patches", "runtime-a"])
                .unwrap()
                .command,
            CliCommand::Runtime {
                command: RuntimeCommand::Patches { id }
            } if id == "runtime-a"
        ));
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "runtime", "install", "runtime-a"])
                .unwrap()
                .command,
            CliCommand::Runtime {
                command: RuntimeCommand::Install { target }
            } if target == "runtime-a"
        ));
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "library"]).unwrap().command,
            CliCommand::Library
        ));
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "cache", "clean", "--kind", "runtime"])
                .unwrap()
                .command,
            CliCommand::Cache {
                command: CacheCommand::Clean {
                    kind: Some(kind),
                    ..
                }
            } if kind == "runtime"
        ));
    }

    #[test]
    fn parser_rejects_unknown_commands() {
        assert!(Cli::try_parse_from(["bdroid", "frobnicate"]).is_err());
    }

    #[test]
    fn parser_accepts_renderer_names_and_native_gl() {
        let cli = Cli::try_parse_from([
            "bdroid",
            "create",
            "gaming",
            "--gpu-mode",
            "nvidia-prolapse",
            "--native-gl",
        ])
        .unwrap();
        match cli.command {
            CliCommand::Create {
                gpu_mode,
                native_gl,
                ..
            } => {
                assert!(matches!(gpu_mode, Some(GpuArg::NvidiaProlapse)));
                assert!(native_gl);
            }
            _ => panic!("expected create"),
        }
        let cli =
            Cli::try_parse_from(["bdroid", "create", "gaming", "--gpu-mode", "auto"]).unwrap();
        match cli.command {
            CliCommand::Create { gpu_mode, .. } => {
                assert!(matches!(gpu_mode, Some(GpuArg::Auto)));
            }
            _ => panic!("expected create"),
        }
    }

    #[test]
    fn parser_rejects_retired_mode_letters() {
        assert!(
            Cli::try_parse_from(["bdroid", "create", "gaming", "--gpu-mode", "angle"]).is_err()
        );
        assert!(Cli::try_parse_from(["bdroid", "create", "gaming", "--native-gl"]).is_err());
    }

    #[test]
    fn parser_accepts_gpu_report() {
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "gpu"]).unwrap().command,
            CliCommand::Gpu { command: None }
        ));
    }

    #[test]
    fn parser_accepts_gpu_switch() {
        match Cli::try_parse_from([
            "bdroid",
            "gpu",
            "switch",
            "glibc-shim",
            "--native-gl",
            "on",
            "--yes",
        ])
        .unwrap()
        .command
        {
            CliCommand::Gpu {
                command:
                    Some(GpuCommand::Switch {
                        mode,
                        native_gl,
                        yes,
                    }),
            } => {
                assert!(matches!(mode, GpuSwitchArg::GlibcShim));
                assert!(matches!(native_gl, Some(GlArg::On)));
                assert!(yes);
            }
            _ => panic!("expected gpu switch"),
        }
    }

    #[test]
    fn parser_accepts_gpu_verify() {
        match Cli::try_parse_from(["bdroid", "gpu", "verify", "gaming"])
            .unwrap()
            .command
        {
            CliCommand::Gpu {
                command: Some(GpuCommand::Verify { name }),
            } => assert_eq!(name, "gaming"),
            _ => panic!("expected gpu verify"),
        }
        assert!(Cli::try_parse_from(["bdroid", "gpu", "verify"]).is_err());
    }

    #[test]
    fn parser_splits_image_download_from_install() {
        match Cli::try_parse_from(["bdroid", "image", "download", "official-a13"])
            .unwrap()
            .command
        {
            CliCommand::Image {
                command:
                    ImageCommand::Download {
                        id, url, official, ..
                    },
            } => {
                assert_eq!(id.as_deref(), Some("official-a13"));
                assert!(url.is_none());
                assert!(!official);
            }
            _ => panic!("expected image download"),
        }
        match Cli::try_parse_from(["bdroid", "image", "install", "official-a13"])
            .unwrap()
            .command
        {
            CliCommand::Image {
                command: ImageCommand::Install { target, url, .. },
            } => {
                assert_eq!(target.as_deref(), Some("official-a13"));
                assert!(url.is_none());
            }
            _ => panic!("expected image install"),
        }
        match Cli::try_parse_from(["bdroid", "image", "list", "--refresh"])
            .unwrap()
            .command
        {
            CliCommand::Image {
                command: ImageCommand::List { refresh, .. },
            } => assert!(refresh),
            _ => panic!("expected image list"),
        }
    }

    #[test]
    fn parser_names_translator_cache_and_instance_commands() {
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "translator", "list"])
                .unwrap()
                .command,
            CliCommand::Translator {
                command: TranslatorCommand::List
            }
        ));
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "translator", "download", "libndk"])
                .unwrap()
                .command,
            CliCommand::Translator {
                command: TranslatorCommand::Download {
                    translator: TranslatorArg::Libndk
                }
            }
        ));
        for command in ["use", "install"] {
            assert!(matches!(
                Cli::try_parse_from(["bdroid", "translator", command, "gaming", "auto"])
                    .unwrap()
                    .command,
                CliCommand::Translator {
                    command: TranslatorCommand::Use {
                        translator: TranslatorChoiceArg::Auto,
                        ..
                    }
                }
            ));
        }
    }

    #[test]
    fn failures_map_to_documented_exit_codes() {
        let failure = |kind| Failure {
            message: "refused".to_owned(),
            hint: None,
            kind: Some(kind),
        };
        assert_eq!(failure(ErrorKind::Precondition).exit_code(), 3);
        assert_eq!(failure(ErrorKind::AuthDenied).exit_code(), 3);
        assert_eq!(failure(ErrorKind::State).exit_code(), 3);
        assert_eq!(failure(ErrorKind::Exists).exit_code(), 3);
        assert_eq!(failure(ErrorKind::InvalidParams).exit_code(), 2);
        assert_eq!(failure(ErrorKind::Cancelled).exit_code(), 130);
        assert_eq!(failure(ErrorKind::Internal).exit_code(), 1);
    }

    #[test]
    fn an_unreachable_daemon_is_a_named_failure() {
        let error: Box<dyn std::error::Error> = Box::new(bdroid_client::ClientError::Io(
            std::io::Error::from(std::io::ErrorKind::NotFound),
        ));
        let failure = Failure::from_error(error.as_ref());
        assert_eq!(failure.kind, Some(ErrorKind::DaemonUnavailable));
        assert_eq!(failure.exit_code(), 1);
        assert!(failure.message.contains("not reachable"));
        assert!(failure.hint.is_some());

        let error: Box<dyn std::error::Error> = "local".into();
        let failure = Failure::from_error(error.as_ref());
        assert_eq!(failure.kind, Some(ErrorKind::Internal));
        assert_eq!(failure.exit_code(), 1);
    }

    #[test]
    fn a_json_failure_carries_message_hint_kind_and_exit_code() {
        let failure = Failure {
            message: "no such instance".to_owned(),
            hint: Some("run `bdroid ls`".to_owned()),
            kind: Some(ErrorKind::NotFound),
        };
        let value = failure_json(&failure, 1);
        assert_eq!(value["message"], "no such instance");
        assert_eq!(value["hint"], "run `bdroid ls`");
        assert_eq!(value["kind"], "E_NOT_FOUND");
        assert_eq!(value["exit_code"], 1);
    }

    #[test]
    fn parser_accepts_start_and_rejects_up_and_ensure() {
        assert!(matches!(
            Cli::try_parse_from(["bdroid", "start", "gaming"])
                .unwrap()
                .command,
            CliCommand::Start { .. }
        ));
        for command in ["up", "ensure"] {
            assert!(Cli::try_parse_from(["bdroid", command, "gaming"]).is_err());
        }
    }

    #[test]
    fn parser_accepts_input_actions_and_hyphen_text() {
        match Cli::try_parse_from(["bdroid", "input", "text", "gaming", "--hello world"])
            .unwrap()
            .command
        {
            CliCommand::Input {
                command: crate::input::InputAction::Text { name, text },
            } => {
                assert_eq!(name, "gaming");
                assert_eq!(text, "--hello world");
            }
            _ => panic!("expected input text"),
        }
        match Cli::try_parse_from([
            "bdroid",
            "input",
            "swipe",
            "gaming",
            "1",
            "2",
            "3",
            "4",
            "--duration",
            "500",
        ])
        .unwrap()
        .command
        {
            CliCommand::Input {
                command: crate::input::InputAction::Swipe { duration, .. },
            } => assert_eq!(duration, 500),
            _ => panic!("expected input swipe"),
        }
    }

    #[test]
    fn parser_requires_a_scope_and_accepts_yes_for_reset() {
        match Cli::try_parse_from(["bdroid", "reset", "gaming", "--data", "--yes"])
            .unwrap()
            .command
        {
            CliCommand::Reset { name, data, yes } => {
                assert_eq!(name, "gaming");
                assert!(data);
                assert!(yes);
            }
            _ => panic!("expected reset"),
        }
        assert!(Cli::try_parse_from(["bdroid", "reset", "gaming"]).is_err());
    }

    #[test]
    fn parser_accepts_force_and_yes_for_delete() {
        match Cli::try_parse_from(["bdroid", "delete", "gaming", "--force", "--yes"])
            .unwrap()
            .command
        {
            CliCommand::Delete { name, force, yes } => {
                assert_eq!(name, "gaming");
                assert!(force);
                assert!(yes);
            }
            _ => panic!("expected delete"),
        }
    }

    #[test]
    fn parser_requires_purge_for_uninstall_yes() {
        match Cli::try_parse_from(["bdroid", "uninstall", "--purge", "--yes"])
            .unwrap()
            .command
        {
            CliCommand::Uninstall { purge, yes, .. } => {
                assert!(purge);
                assert!(yes);
            }
            _ => panic!("expected uninstall"),
        }
        assert!(Cli::try_parse_from(["bdroid", "uninstall", "--yes"]).is_err());
        assert!(Cli::try_parse_from(["bdroid", "uninstall", "--launcher"]).is_ok());
        assert!(Cli::try_parse_from(["bdroid", "uninstall", "--keep-data"]).is_ok());
        assert!(Cli::try_parse_from(["bdroid", "uninstall", "--launcher", "--purge"]).is_err());
        assert!(Cli::try_parse_from(["bdroid", "uninstall", "--keep-data", "--purge"]).is_err());
        assert!(Cli::try_parse_from(["bdroid", "uninstall", "--launcher", "--keep-data"]).is_err());
    }

    #[test]
    fn destructive_helper_refuses_without_yes_in_json_mode() {
        let error = crate::instance::confirm_destructive(true, false, "delete gaming")
            .expect_err("missing --yes must be refused");
        let failure = Failure::from_error(error.as_ref());
        assert_eq!(failure.kind, Some(ErrorKind::Precondition));
        assert_eq!(failure.exit_code(), 3);
        assert!(crate::instance::confirm_destructive(true, true, "delete gaming").is_ok());
    }

    #[test]
    fn parser_accepts_wait_for_foreground() {
        match Cli::try_parse_from([
            "bdroid",
            "wait",
            "gaming",
            "--foreground",
            "com.example.game",
            "--timeout",
            "15",
        ])
        .unwrap()
        .command
        {
            CliCommand::Wait {
                name,
                foreground,
                timeout,
            } => {
                assert_eq!(name, "gaming");
                assert_eq!(foreground, "com.example.game");
                assert_eq!(timeout, 15);
            }
            _ => panic!("expected wait"),
        }
    }

    #[test]
    fn parser_accepts_bench_with_a_default_and_explicit_length() {
        match Cli::try_parse_from(["bdroid", "bench", "gaming"])
            .unwrap()
            .command
        {
            CliCommand::Bench {
                name,
                package,
                seconds,
            } => {
                assert_eq!(name, "gaming");
                assert_eq!(package, None);
                assert_eq!(seconds, 10);
            }
            _ => panic!("expected bench"),
        }
        match Cli::try_parse_from([
            "bdroid",
            "bench",
            "gaming",
            "--package",
            "com.example.game",
            "--seconds",
            "30",
        ])
        .unwrap()
        .command
        {
            CliCommand::Bench {
                name,
                package,
                seconds,
            } => {
                assert_eq!(name, "gaming");
                assert_eq!(package.as_deref(), Some("com.example.game"));
                assert_eq!(seconds, 30);
            }
            _ => panic!("expected bench"),
        }
    }

    #[test]
    fn parser_accepts_trace_with_a_default_and_explicit_length() {
        match Cli::try_parse_from(["bdroid", "trace", "gaming"])
            .unwrap()
            .command
        {
            CliCommand::Trace {
                name,
                package,
                seconds,
            } => {
                assert_eq!(name, "gaming");
                assert_eq!(package, None);
                assert_eq!(seconds, 10);
            }
            _ => panic!("expected trace"),
        }
        match Cli::try_parse_from([
            "bdroid",
            "trace",
            "gaming",
            "--package",
            "com.example.game",
            "--seconds",
            "30",
        ])
        .unwrap()
        .command
        {
            CliCommand::Trace {
                name,
                package,
                seconds,
            } => {
                assert_eq!(name, "gaming");
                assert_eq!(package.as_deref(), Some("com.example.game"));
                assert_eq!(seconds, 30);
            }
            _ => panic!("expected trace"),
        }
    }

    #[test]
    fn parser_accepts_crash_with_an_optional_package() {
        match Cli::try_parse_from(["bdroid", "crash", "gaming"])
            .unwrap()
            .command
        {
            CliCommand::Crash { name, package } => {
                assert_eq!(name, "gaming");
                assert_eq!(package, None);
            }
            _ => panic!("expected crash"),
        }
        match Cli::try_parse_from(["bdroid", "crash", "gaming", "--package", "com.example.game"])
            .unwrap()
            .command
        {
            CliCommand::Crash { name, package } => {
                assert_eq!(name, "gaming");
                assert_eq!(package.as_deref(), Some("com.example.game"));
            }
            _ => panic!("expected crash"),
        }
    }

    #[test]
    fn parser_accepts_health_for_one_instance() {
        match Cli::try_parse_from(["bdroid", "health", "gaming"])
            .unwrap()
            .command
        {
            CliCommand::Health { name, repair } => {
                assert_eq!(name, "gaming");
                assert!(!repair);
            }
            _ => panic!("expected health"),
        }
        match Cli::try_parse_from(["bdroid", "health", "gaming", "--repair"])
            .unwrap()
            .command
        {
            CliCommand::Health { repair, .. } => assert!(repair),
            _ => panic!("expected health"),
        }
        assert!(Cli::try_parse_from(["bdroid", "health"]).is_err());
    }

    #[test]
    fn local_refusals_and_cancellations_keep_their_exit_codes() {
        let refused: Box<dyn std::error::Error> = refused("need --yes");
        let failure = Failure::from_error(refused.as_ref());
        assert_eq!(failure.message, "need --yes");
        assert_eq!(failure.kind, Some(ErrorKind::Precondition));
        assert_eq!(failure.exit_code(), 3);

        let cancelled: Box<dyn std::error::Error> = cancelled("cancelled before any change");
        let failure = Failure::from_error(cancelled.as_ref());
        assert_eq!(failure.kind, Some(ErrorKind::Cancelled));
        assert_eq!(failure.exit_code(), 130);
    }

    #[test]
    fn adb_shell_accepts_an_exit_code_flag() {
        match Cli::try_parse_from(["bdroid", "adb", "shell", "gaming", "--exit-code", "id"])
            .unwrap()
            .command
        {
            CliCommand::Adb {
                command:
                    AdbCommand::Shell {
                        exit_code, args, ..
                    },
            } => {
                assert!(exit_code);
                assert_eq!(args, ["id"]);
            }
            _ => panic!("expected adb shell"),
        }
    }
}
