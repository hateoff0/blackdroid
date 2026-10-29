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

use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, ExitCode};

use bdroid_client::Client;
use bdroid_proto::{
    ArmTranslator, DaemonStatus, DisplayMode, InstanceList, InstanceState, TranslatorInstallParams,
    TranslatorResult, WindowScale,
};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;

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
    Doctor,
    /// One-time privileged setup: allowlist, directories and systemd units.
    Setup,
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
    /// Create an instance through bdroidd and bdroid-rootd.
    Create {
        name: String,
        #[arg(long, value_enum, default_value_t = ModeArg::Shell)]
        mode: ModeArg,
        #[arg(long, value_enum, default_value_t = ScaleArg::Stretch)]
        scale: ScaleArg,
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
    /// List instances from the daemon registry.
    Ls,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ModeArg {
    Shell,
    Direct,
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
    Install { bundle: PathBuf },
    Remove { id: String },
    Use { name: String, runtime: String },
    Rollback { name: String },
}

#[derive(Debug, Subcommand)]
enum DaemonCommand {
    /// Show the daemon version and instance count.
    Status,
}

#[derive(Debug, Serialize)]
struct Check {
    name: &'static str,
    ok: bool,
    detail: String,
    remedy: String,
}

#[derive(Debug, Serialize)]
struct Doctor {
    ok: bool,
    socket: String,
    checks: Vec<Check>,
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
        CliCommand::Doctor => doctor(&socket, cli.json),
        CliCommand::Setup => admin_args(&["setup"]),
        CliCommand::Uninstall { purge } => {
            if purge {
                admin_args(&["uninstall", "--purge"])
            } else {
                admin_args(&["uninstall"])
            }
        }
        CliCommand::Daemon {
            command: DaemonCommand::Status,
        } => daemon_status(&socket, cli.json),
        CliCommand::Create { name, mode, scale } => {
            create_instance(&socket, &name, mode.into(), scale.into(), cli.json)
        }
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
        } => admin_operation("runtime.remove", &id),
        CliCommand::Runtime {
            command: RuntimeCommand::Use { name, runtime },
        } => use_runtime(&socket, &name, &runtime, cli.json),
        CliCommand::Runtime {
            command: RuntimeCommand::Rollback { name },
        } => rollback_runtime(&socket, &name, cli.json),
        CliCommand::Image {
            command:
                ImageCommand::List {
                    installed,
                    android_version,
                    variant,
                    arch,
                },
        } => list_image_catalog(&socket, installed, android_version, variant, arch, cli.json),
        CliCommand::Image {
            command:
                ImageCommand::Download {
                    android_version,
                    variant,
                    vendor,
                    arch,
                },
        } => download_official_image(&socket, &android_version, &variant, &vendor, arch, cli.json),
        CliCommand::Image {
            command:
                ImageCommand::Install {
                    bundle,
                    url,
                    official,
                    system_type,
                    vendor_type,
                    arch,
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
        CliCommand::Ls => list_instances(&socket, cli.json),
    }
}

fn doctor(socket: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut checks = Vec::new();
    checks.push(Check {
        name: "binder",
        ok: binder_ready(),
        detail: "binder module or binderfs mount".to_owned(),
        remedy: "enable CONFIG_ANDROID_BINDER_IPC and mount binderfs".to_owned(),
    });
    for (name, program, flag) in [
        ("lxc-info", "lxc-info", "--version"),
        ("lxc-start", "lxc-start", "--version"),
        ("python3", "python3", "--version"),
        ("curl", "curl", "--version"),
        ("unzip", "unzip", "-v"),
    ] {
        let output = ProcessCommand::new(program).arg(flag).output();
        checks.push(Check {
            name,
            ok: output.as_ref().is_ok_and(|o| o.status.success()),
            detail: match output {
                Ok(output) => String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                Err(e) => e.to_string(),
            },
            remedy: format!("install {program}"),
        });
    }
    let mut daemon_error = None;
    let mut daemon_ok = false;
    for _ in 0..10 {
        match Client::connect(socket) {
            Ok(_) => {
                daemon_ok = true;
                break;
            }
            Err(e) => {
                daemon_error = Some(e.to_string());
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    checks.push(Check {
        name: "daemon",
        ok: daemon_ok,
        detail: match daemon_ok {
            true => socket.display().to_string(),
            false => daemon_error.unwrap_or_else(|| "not reachable".to_owned()),
        },
        remedy: "systemctl --user enable --now bdroidd".to_owned(),
    });
    let rootd_socket = std::env::var("BDROID_ROOTD_SOCKET")
        .unwrap_or_else(|_| "/run/bdroid/rootd.sock".to_owned());
    checks.push(Check {
        name: "rootd-socket",
        ok: Path::new(&rootd_socket).exists(),
        detail: rootd_socket.clone(),
        remedy: "sudo systemctl enable --now bdroid-rootd".to_owned(),
    });
    let allowlist = std::fs::read_to_string("/etc/bdroid/rootd.toml");
    let uid = ProcessCommand::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|text| text.trim().parse::<u32>().ok())
        .unwrap_or_default();
    checks.push(Check {
        name: "allowlist",
        ok: allowlist
            .as_ref()
            .is_ok_and(|text| text.contains(&uid.to_string())),
        detail: match allowlist {
            Ok(_) => format!("/etc/bdroid/rootd.toml includes uid {uid}"),
            Err(e) => e.to_string(),
        },
        remedy: "sudo bdroid setup".to_owned(),
    });
    let rootd_unit = ProcessCommand::new("systemctl")
        .args(["is-active", "bdroid-rootd.service"])
        .output();
    checks.push(Check {
        name: "rootd-unit",
        ok: rootd_unit
            .as_ref()
            .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "active"),
        detail: match rootd_unit {
            Ok(output) => String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            Err(e) => e.to_string(),
        },
        remedy: "sudo systemctl enable --now bdroid-rootd".to_owned(),
    });
    let daemon_unit = ProcessCommand::new("systemctl")
        .args(["--user", "is-active", "bdroidd.service"])
        .output();
    checks.push(Check {
        name: "daemon-unit",
        ok: daemon_unit
            .as_ref()
            .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "active"),
        detail: match daemon_unit {
            Ok(output) => String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            Err(e) => e.to_string(),
        },
        remedy: "systemctl --user enable --now bdroidd".to_owned(),
    });
    for name in ["runtimes", "images", "instances"] {
        let dir = Path::new("/var/lib/bdroid").join(name);
        checks.push(Check {
            name: match name {
                "runtimes" => "runtime-dir",
                "images" => "image-dir",
                _ => "instance-dir",
            },
            ok: dir.is_dir(),
            detail: dir.display().to_string(),
            remedy: "sudo bdroid setup".to_owned(),
        });
    }
    let report = Doctor {
        ok: checks.iter().all(|c| c.ok),
        socket: socket.display().to_string(),
        checks,
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        for check in &report.checks {
            println!(
                "{}  {:<12} {}",
                if check.ok { "PASS" } else { "FAIL" },
                check.name,
                check.detail
            );
            if !check.ok && !check.remedy.is_empty() {
                println!("      → {}", check.remedy);
            }
        }
        println!("RESULT: {}", if report.ok { "ok" } else { "failed" });
    }
    Ok(if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn daemon_status(socket: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let status: DaemonStatus = client.status()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&status)?);
    } else {
        println!("pid:       {}", status.pid);
        println!("version:   {}", status.version);
        println!("protocol:  {}", status.protocol);
        println!("instances: {}", status.instances);
    }
    Ok(ExitCode::SUCCESS)
}

fn container_op(
    socket: &Path,
    name: &str,
    start: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = if start {
        client.start_container(name)?
    } else {
        client.stop_container(name)?
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} {}", result.id, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

fn adb_op(
    socket: &Path,
    name: &str,
    start: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = if start {
        client.adb_start(name)?
    } else {
        client.adb_stop(name)?
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} adb port {} {}", result.id, result.port, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

fn print_translator(result: TranslatorResult) {
    println!(
        "{} translator {} {}",
        result.id,
        translator_name(result.translator),
        result.state
    );
}

fn translator_name(translator: ArmTranslator) -> &'static str {
    match translator {
        ArmTranslator::None => "none",
        ArmTranslator::Libndk => "libndk",
        ArmTranslator::Libhoudini => "libhoudini",
    }
}

fn translator_install(
    socket: &Path,
    name: &str,
    translator: ArmTranslator,
    source: Option<PathBuf>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let params = TranslatorInstallParams {
        name: name.to_owned(),
        translator,
        source: source.map(|path| path.display().to_string()),
        source_home: String::new(),
    };
    let mut client = Client::connect(socket)?;
    let result = client.translator_apply(params)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_translator(result);
    }
    Ok(ExitCode::SUCCESS)
}

fn admin_operation(command: &str, argument: &str) -> Result<ExitCode, Box<dyn std::error::Error>> {
    admin_args(&[command, argument])
}

fn admin_args(args: &[&str]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let binary = std::env::var("BDROID_ROOTD").unwrap_or_else(|_| {
        let installed = Path::new("/usr/libexec/bdroid/bdroid-rootd");
        if installed.is_file() {
            installed.display().to_string()
        } else {
            "bdroid-rootd".to_owned()
        }
    });
    let root = ProcessCommand::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .is_some_and(|text| text.trim() == "0");
    let status = if root {
        ProcessCommand::new(binary)
            .arg("admin")
            .args(args)
            .status()?
    } else {
        ProcessCommand::new("pkexec")
            .arg(binary)
            .arg("admin")
            .args(args)
            .status()?
    };
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn download_official_image(
    socket: &Path,
    android_version: &str,
    variant: &str,
    vendor: &str,
    arch: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let system_type = match variant.to_ascii_lowercase().as_str() {
        "vanilla" => "VANILLA",
        "gapps" => "GAPPS",
        other => return Err(format!("variant must be vanilla or gapps, not {other}").into()),
    };
    let mut client = Client::connect(socket)?;
    let result = client.download_official_image(bdroid_proto::ImageDownloadOfficialParams {
        android_version: Some(android_version.to_owned()),
        arch,
        system_type: Some(system_type.to_owned()),
        vendor_type: Some(vendor.to_owned()),
    })?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("downloaded {} to {}", result.id, result.bundle);
    }
    admin_operation("image.install", &result.bundle)
}

struct ImageInstallOptions {
    bundle: Option<PathBuf>,
    url: Option<String>,
    official: bool,
    system_type: String,
    vendor_type: String,
    arch: Option<String>,
}

fn install_image(
    socket: &Path,
    options: ImageInstallOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let ImageInstallOptions {
        bundle,
        url,
        official,
        system_type,
        vendor_type,
        arch,
    } = options;
    if official && (bundle.is_some() || url.is_some()) {
        return Err("pass --official, a bundle path, or --url, not several".into());
    }
    let result = if let Some(url) = url {
        let mut client = Client::connect(socket)?;
        client.download_image(bdroid_proto::ImageDownloadParams { url })?
    } else if official {
        let mut client = Client::connect(socket)?;
        client.download_official_image(bdroid_proto::ImageDownloadOfficialParams {
            android_version: None,
            arch,
            system_type: Some(system_type),
            vendor_type: Some(vendor_type),
        })?
    } else if let Some(bundle) = bundle {
        let path = bundle.display().to_string();
        return admin_operation("image.install", &path);
    } else {
        return Err("pass --official, a bundle path, or --url".into());
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("downloaded {} to {}", result.id, result.bundle);
    }
    admin_operation("image.install", &result.bundle)
}

fn use_image(
    socket: &Path,
    name: &str,
    system: &str,
    vendor: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.use_image(bdroid_proto::ImageUseParams {
        name: name.to_owned(),
        system: system.to_owned(),
        vendor,
    })?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!(
            "{} images {} / {}",
            result.name, result.image_system, result.image_vendor
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn list_image_catalog(
    socket: &Path,
    installed: bool,
    android_version: Option<String>,
    variant: Option<String>,
    arch: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    if installed {
        return print_installed_images(&client.list_images()?, json);
    }
    let installed_ids: Vec<String> = client
        .list_images()
        .map(|list| list.images.into_iter().map(|image| image.id).collect())
        .unwrap_or_default();
    let catalog = client.list_official_images(bdroid_proto::ImageCatalogParams {
        android_version,
        arch,
    })?;
    let wanted = variant.map(|value| value.to_ascii_uppercase());
    let mut rows = Vec::new();
    for entry in &catalog.images {
        if wanted
            .as_deref()
            .is_some_and(|wanted| wanted != entry.variant)
        {
            continue;
        }
        let status = if installed_ids.iter().any(|id| id == &entry.id) {
            "installed"
        } else if entry.cached {
            "downloaded"
        } else {
            "available"
        };
        rows.push(serde_json::json!({
            "id": entry.id,
            "android": entry.android,
            "variant": entry.variant,
            "channel": entry.channel,
            "size": entry.size,
            "status": status,
        }));
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "source": catalog.source,
                "images": rows,
            }))?
        );
    } else {
        println!("source: {}", catalog.source);
        println!(
            "{:<58} {:<8} {:<8} {:>10} STATUS",
            "ID", "ANDROID", "VARIANT", "SIZE"
        );
        for row in &rows {
            println!(
                "{:<58} {:<8} {:<8} {:>10} {}",
                row["id"].as_str().unwrap_or_default(),
                row["android"].as_str().unwrap_or_default(),
                row["variant"].as_str().unwrap_or_default(),
                human_size(row["size"].as_u64().unwrap_or_default()),
                row["status"].as_str().unwrap_or_default()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn human_size(bytes: u64) -> String {
    let gib = bytes as f64 / 1024.0 / 1024.0 / 1024.0;
    format!("{gib:.1} GiB")
}

fn print_installed_images(
    list: &bdroid_proto::ImageList,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if json {
        println!("{}", serde_json::to_string_pretty(list)?);
    } else {
        println!("{:<58} {:<8} {:<8} STATUS", "ID", "ANDROID", "VARIANT");
        for image in &list.images {
            let status = image.broken.as_deref().unwrap_or("installed");
            println!(
                "{:<58} {:<8} {:<8} {}",
                image.id, image.android, image.variant, status
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_binding(result: bdroid_proto::RuntimeBindingResult) {
    match result.previous_runtime_id {
        Some(previous) => println!(
            "{} runtime {} (previous {previous})",
            result.id, result.runtime_id
        ),
        None => println!("{} runtime {}", result.id, result.runtime_id),
    }
}

fn use_runtime(
    socket: &Path,
    name: &str,
    runtime: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.use_runtime(name, runtime)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_binding(result);
    }
    Ok(ExitCode::SUCCESS)
}

fn rollback_runtime(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.rollback_runtime(name)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_binding(result);
    }
    Ok(ExitCode::SUCCESS)
}

fn list_runtimes(socket: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list = client.list_runtimes()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        println!(
            "{:<34} {:<7} {:<8} {:<8} STATUS",
            "ID", "FAMILY", "VERSION", "PATCHES"
        );
        for runtime in &list.runtimes {
            let family = match runtime.family {
                bdroid_proto::RuntimeFamily::Stock => "stock",
                bdroid_proto::RuntimeFamily::Nvidia => "nvidia",
            };
            let status = runtime.broken.as_deref().unwrap_or("installed");
            println!(
                "{:<34} {:<7} {:<8} {:<8} {}",
                runtime.id, family, runtime.waydroid_version, runtime.patches, status
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn translator_verify(socket: &Path, name: &str) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.adb_shell(
        name,
        vec!["getprop".to_owned(), "ro.product.cpu.abilist".to_owned()],
    )?;
    let abilist = result.output.trim();
    let ok = abilist.split(',').any(|abi| abi == "arm64-v8a")
        && abilist.split(',').any(|abi| abi == "armeabi-v7a");
    println!("{name} abilist: {abilist}");
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn translator_remove(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.translator_remove(name)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_translator(result);
    }
    Ok(ExitCode::SUCCESS)
}

fn adb_connect(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.adb_connect(name)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} adb port {} {}", result.id, result.port, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

fn adb_package(
    socket: &Path,
    name: &str,
    value: &str,
    install: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = if install {
        client.adb_install(name, value)?
    } else {
        client.adb_uninstall(name, value)?
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} adb port {} {}", result.id, result.port, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

fn adb_shell(
    socket: &Path,
    name: &str,
    args: Vec<String>,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.adb_shell(name, args)?;
    print!("{}", result.output);
    if !result.output.ends_with('\n') {
        println!();
    }
    Ok(ExitCode::SUCCESS)
}

fn session(socket: &Path, name: &str, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.start_session(name)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} {}", result.id, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

fn create_instance(
    socket: &Path,
    name: &str,
    mode: DisplayMode,
    scale: WindowScale,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.create_instance(name, mode, scale)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("created {}", result.id);
    }
    Ok(ExitCode::SUCCESS)
}

fn list_instances(socket: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list: InstanceList = client.list_instances()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        for instance in &list.instances {
            let state = match instance.state {
                InstanceState::Stopped => "stopped",
                InstanceState::Starting => "starting",
                InstanceState::Running => "running",
                InstanceState::Stopping => "stopping",
                InstanceState::Frozen => "frozen",
                InstanceState::Broken => "broken",
            };
            let broken = instance.broken.as_deref().unwrap_or("");
            println!(
                "{:<32} {:<9} {:<8} {}",
                instance.id,
                state,
                format!("{:?}", instance.display_mode).to_lowercase(),
                format!("{} {}", instance.adb_port, broken).trim_end()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn binder_ready() -> bool {
    if Path::new("/dev/binderfs").exists() || Path::new("/dev/binder").exists() {
        return true;
    }
    if std::fs::read_to_string("/proc/filesystems")
        .is_ok_and(|text| text.lines().any(|line| line.trim() == "binder"))
    {
        return true;
    }
    std::fs::read_dir("/dev").is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("binderfs"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
