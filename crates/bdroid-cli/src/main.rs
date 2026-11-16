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
mod config;
mod doctor;
mod images;
mod instance;
mod keymap;
mod preflight;
mod runtime;
mod translator;

use bdroid_proto::{ArmTranslator, DisplayMode, GpuMode, WaydroidOptions, WindowScale};
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use std::process::ExitCode;

use crate::adb::{adb_connect, adb_op, adb_package, adb_shell};
use crate::admin::{admin_args, admin_operation};
use crate::config::{ConfigCommand, run as run_config};
use crate::doctor::{daemon_status, doctor};
use crate::images::{
    ImageInstallOptions, download_official_image, install_image, list_image_catalog, use_image,
};
use crate::instance::{
    container_op, create_instance, delete_instance, list_instances, prepare_instance, session,
};
use crate::keymap::{KeymapCommand, run as run_keymap};
use crate::preflight::run as preflight;
use crate::runtime::{
    ensure_not_default, list_runtimes, rollback_runtime, set_runtime_default, use_runtime,
};
use crate::translator::{translator_install, translator_remove, translator_verify};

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
    /// Check the host and the daemon without changing anything.
    Doctor {
        /// Host-only preflight: check prerequisites, not the installed daemon.
        #[arg(long)]
        preflight: bool,
    },
    /// One-time privileged setup: allowlist, directories and systemd units.
    Setup {
        /// Check the host without changing anything.
        #[arg(long, conflicts_with = "dry_run")]
        check: bool,
        /// Print the changes setup would make without writing them.
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove units and allowlist; keep runtimes/images/instances by default.
    Uninstall {
        #[arg(long)]
        purge: bool,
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
        #[arg(long, value_enum, default_value_t = ModeArg::Shell)]
        mode: ModeArg,
        #[arg(long, value_enum, default_value_t = ScaleArg::Stretch)]
        scale: ScaleArg,
        /// Runtime bundle id; defaults to the user default, then rootd's bootstrap.
        #[arg(long)]
        runtime: Option<String>,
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
        /// Per-instance NVIDIA mode: angle (A), native (B), glibc-shim (E),
        /// glibc-shim-native (F) or venus (G).
        #[arg(long, value_enum)]
        gpu_mode: Option<GpuArg>,
        /// Do not start a host ADB server for this instance.
        #[arg(long)]
        no_adb: bool,
    },
    /// Re-run prepare for an existing instance (migration after a runtime/base update).
    Prepare {
        name: String,
        #[arg(long, value_enum, default_value_t = ModeArg::Shell)]
        mode: ModeArg,
        #[arg(long, value_enum, default_value_t = ScaleArg::Stretch)]
        scale: ScaleArg,
        /// Runtime bundle id; defaults to the user default, then rootd's bootstrap.
        #[arg(long)]
        runtime: Option<String>,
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
        /// Per-instance NVIDIA mode: angle (A), native (B), glibc-shim (E),
        /// glibc-shim-native (F) or venus (G).
        #[arg(long, value_enum)]
        gpu_mode: Option<GpuArg>,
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
    },
    /// Start the root container supervisor for an instance.
    Start { name: String },
    /// Stop the instance container.
    Stop { name: String },
    /// Start the desktop-user Waydroid session.
    Session { name: String },
    /// Per-instance ADB server.
    Adb {
        #[command(subcommand)]
        command: AdbCommand,
    },
    /// ARM translator installation.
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
    /// Per-instance keyboard/mouse to touch profiles.
    Keymap {
        #[command(subcommand)]
        command: KeymapCommand,
    },
    /// List instances from the daemon registry.
    Ls,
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

#[derive(Debug, Clone, Copy, ValueEnum)]
enum GpuArg {
    /// ANGLE on the NVK Vulkan HAL (mode A).
    Angle,
    /// The driver mode's own GLES, NVIDIA NVRM (mode B).
    Native,
    /// Host glibc shim, ANGLE over the host Vulkan driver (mode E).
    GlibcShim,
    /// Host glibc shim with its native GL front (mode F).
    GlibcShimNative,
    /// Venus guest Mesa over the host render server (mode G).
    Venus,
}

impl From<GpuArg> for GpuMode {
    fn from(value: GpuArg) -> Self {
        match value {
            GpuArg::Angle => Self::Angle,
            GpuArg::Native => Self::Native,
            GpuArg::GlibcShim => Self::GlibcShim,
            GpuArg::GlibcShimNative => Self::GlibcShimNative,
            GpuArg::Venus => Self::Venus,
        }
    }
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
enum AdbCommand {
    Start {
        name: String,
    },
    Stop {
        name: String,
    },
    Connect {
        name: String,
    },
    Install {
        name: String,
        apk: String,
    },
    Uninstall {
        name: String,
        package: String,
    },
    Shell {
        name: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
enum TranslatorCommand {
    Install {
        name: String,
        #[arg(long, value_enum, default_value_t = TranslatorArg::Libndk)]
        translator: TranslatorArg,
        /// Local extracted translator payload under ~/.local/share/bdroid/translators.
        #[arg(long)]
        source: Option<PathBuf>,
    },
    Remove {
        name: String,
    },
    Verify {
        name: String,
    },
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

#[derive(Debug, Subcommand)]
enum ImageCommand {
    List {
        #[arg(long, help = "Show only installed images")]
        installed: bool,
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
    Download {
        #[arg(long, default_value = "13")]
        android_version: String,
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
    Install {
        bundle: Option<PathBuf>,
        #[arg(long)]
        url: Option<String>,
        /// Download the latest official Waydroid system and vendor images.
        #[arg(long)]
        official: bool,
        #[arg(long, default_value = "VANILLA")]
        system_type: String,
        #[arg(long, default_value = "MAINLINE")]
        vendor_type: String,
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
enum RuntimeCommand {
    List,
    Install {
        bundle: PathBuf,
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

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("bdroid: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let socket = cli.socket.unwrap_or_else(bdroid_core::socket_path);
    match cli.command {
        CliCommand::Doctor {
            preflight: host_only,
        } => {
            if host_only {
                preflight(cli.json)
            } else {
                doctor(&socket, cli.json)
            }
        }
        CliCommand::Setup { check, dry_run } => {
            if check {
                preflight(cli.json)
            } else if dry_run {
                admin_args(&["setup", "--dry-run"])
            } else {
                admin_args(&["setup"])
            }
        }
        CliCommand::Uninstall { purge } => {
            if let Ok(mut client) = bdroid_client::Client::connect(&socket)
                && let Ok(list) = client.list_instances()
            {
                for instance in list.instances {
                    if instance.state != bdroid_proto::InstanceState::Stopped {
                        let _ = client.stop_container(&instance.id);
                    }
                }
            }
            if purge {
                admin_args(&["uninstall", "--purge"])
            } else {
                admin_args(&["uninstall"])
            }
        }
        CliCommand::Daemon {
            command: DaemonCommand::Status,
        } => daemon_status(&socket, cli.json),
        CliCommand::Create {
            name,
            mode,
            scale,
            runtime,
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
            no_adb,
        } => create_instance(
            &socket,
            &name,
            mode.into(),
            scale.into(),
            runtime.as_deref(),
            &WaydroidOptions {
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
                gpu_mode: gpu_mode.map(Into::into),
                adb: no_adb.then_some(false),
            },
            cli.json,
        ),
        CliCommand::Prepare {
            name,
            mode,
            scale,
            runtime,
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
            no_adb,
        } => prepare_instance(
            &socket,
            &name,
            mode.into(),
            scale.into(),
            runtime.as_deref(),
            &WaydroidOptions {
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
                gpu_mode: gpu_mode.map(Into::into),
                adb: no_adb.then_some(false),
            },
            cli.json,
        ),
        CliCommand::Config { command } => run_config(command, cli.json),
        CliCommand::Delete { name, force } => delete_instance(&socket, &name, force, cli.json),
        CliCommand::Start { name } => container_op(&socket, &name, true, cli.json),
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
            command: AdbCommand::Install { name, apk },
        } => adb_package(&socket, &name, &apk, true, cli.json),
        CliCommand::Adb {
            command: AdbCommand::Uninstall { name, package },
        } => adb_package(&socket, &name, &package, false, cli.json),
        CliCommand::Adb {
            command: AdbCommand::Shell { name, args },
        } => adb_shell(&socket, &name, args),
        CliCommand::Translator {
            command:
                TranslatorCommand::Install {
                    name,
                    translator,
                    source,
                },
        } => translator_install(&socket, &name, translator.into(), source, cli.json),
        CliCommand::Translator {
            command: TranslatorCommand::Remove { name },
        } => translator_remove(&socket, &name, cli.json),
        CliCommand::Translator {
            command: TranslatorCommand::Verify { name },
        } => translator_verify(&socket, &name),
        CliCommand::Runtime {
            command: RuntimeCommand::List,
        } => list_runtimes(&socket, cli.json),
        CliCommand::Runtime {
            command: RuntimeCommand::Install { bundle },
        } => admin_operation("runtime.install", &bundle.display().to_string()),
        CliCommand::Runtime {
            command: RuntimeCommand::Remove { id },
        } => {
            let config = bdroid_core::load_user_config(&bdroid_core::config_path())?;
            ensure_not_default(&id, &config)?;
            admin_operation("runtime.remove", &id)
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
                    android_version,
                    variant,
                    arch,
                    base_url,
                },
        } => list_image_catalog(
            &socket,
            installed,
            android_version,
            variant,
            arch,
            base_url,
            cli.json,
        ),
        CliCommand::Image {
            command:
                ImageCommand::Download {
                    android_version,
                    variant,
                    vendor,
                    arch,
                    base_url,
                },
        } => download_official_image(
            &socket,
            &android_version,
            &variant,
            &vendor,
            arch,
            base_url,
            cli.json,
        ),
        CliCommand::Image {
            command:
                ImageCommand::Install {
                    bundle,
                    url,
                    official,
                    system_type,
                    vendor_type,
                    arch,
                    base_url,
                },
        } => install_image(
            &socket,
            ImageInstallOptions {
                bundle,
                url,
                official,
                system_type,
                vendor_type,
                arch,
                base_url,
            },
            cli.json,
        ),
        CliCommand::Image {
            command: ImageCommand::Remove { id },
        } => admin_operation("image.remove", &id),
        CliCommand::Image {
            command:
                ImageCommand::Use {
                    name,
                    system,
                    vendor,
                },
        } => use_image(&socket, &name, &system, vendor, cli.json),
        CliCommand::Keymap { command } => run_keymap(command, cli.json),
        CliCommand::Ls => list_instances(&socket, cli.json),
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
                dry_run: false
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
                dry_run: true
            }
        ));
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
        assert!(matches!(cli.command, CliCommand::Ls));
    }

    #[test]
    fn parser_rejects_unknown_commands() {
        assert!(Cli::try_parse_from(["bdroid", "frobnicate"]).is_err());
    }
}
