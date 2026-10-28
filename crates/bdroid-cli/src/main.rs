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
    List,
    Install {
        bundle: Option<PathBuf>,
        #[arg(long)]
        url: Option<String>,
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
            command: ImageCommand::List,
        } => list_images(&socket, cli.json),
        CliCommand::Image {
            command: ImageCommand::Install { bundle, url },
        } => install_image(&socket, bundle, url, cli.json),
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
    });
    let lxc = ProcessCommand::new("lxc-info").arg("--version").output();
    checks.push(Check {
        name: "lxc",
        ok: lxc.as_ref().is_ok_and(|o| o.status.success()),
        detail: match lxc {
            Ok(output) => String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            Err(e) => e.to_string(),
        },
    });
    let daemon = Client::connect(socket);
    checks.push(Check {
        name: "daemon",
        ok: daemon.is_ok(),
        detail: match &daemon {
            Ok(_) => socket.display().to_string(),
            Err(e) => e.to_string(),
        },
    });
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
                "{}  {:<8} {}",
                if check.ok { "PASS" } else { "FAIL" },
                check.name,
                check.detail
            );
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
    let binary = std::env::var("BDROID_ROOTD").unwrap_or_else(|_| "bdroid-rootd".to_owned());
    let status = ProcessCommand::new("pkexec")
        .arg(binary)
        .arg("admin")
        .arg(command)
        .arg(argument)
        .status()?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn install_image(
    socket: &Path,
    bundle: Option<PathBuf>,
    url: Option<String>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let bundle = match (bundle, url) {
        (Some(bundle), None) => bundle,
        (None, Some(url)) => {
            let mut client = Client::connect(socket)?;
            let result = client.download_image(bdroid_proto::ImageDownloadParams { url })?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("downloaded {} to {}", result.id, result.bundle);
            }
            PathBuf::from(result.bundle)
        }
        (Some(_), Some(_)) => {
            return Err("pass either a bundle path or --url, not both".into());
        }
        (None, None) => return Err("pass a bundle path or --url".into()),
    };
    admin_operation("image.install", &bundle.display().to_string())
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

fn list_images(socket: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list = client.list_images()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        println!(
            "{:<30} {:<8} {:<8} {:<10} STATUS",
            "ID", "ANDROID", "VARIANT", "CHANNEL"
        );
        for image in &list.images {
            let status = image.broken.as_deref().unwrap_or("installed");
            println!(
                "{:<30} {:<8} {:<8} {:<10} {}",
                image.id, image.android, image.variant, image.channel, status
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
