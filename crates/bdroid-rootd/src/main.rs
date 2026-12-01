// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid-rootd`: run the narrow privileged service, or one admin operation.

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
use std::process::ExitCode;

use bdroid_rootd::{
    ALLOWLIST, DEFAULT_HOME, DEFAULT_IMAGES, DEFAULT_RUNTIMES, DEFAULT_SOCKET, RootdServer,
    SetupPaths, SwitchError, activate_rootd, install_dependencies, install_image, install_runtime,
    invoking_uid, load_allowlist, load_runtime, next_steps, remove_image, remove_runtime, setup,
    setup_dry_run, switch_gpu, uninstall, uninstall_launcher, user_daemon_steps,
};

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().is_some_and(|arg| arg == "admin") {
        return admin(&argv[1..]);
    }
    service(argv)
}

fn service(argv: Vec<String>) -> ExitCode {
    let mut home = PathBuf::from(DEFAULT_HOME);
    let mut runtimes = PathBuf::from(DEFAULT_RUNTIMES);
    let mut images = PathBuf::from(DEFAULT_IMAGES);
    let mut dbus = PathBuf::from("/etc/dbus-1/system.d");
    let mut socket = PathBuf::from(DEFAULT_SOCKET);
    let mut config = PathBuf::from(ALLOWLIST);
    let mut args = argv.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => match args.next() {
                Some(value) => home = PathBuf::from(value),
                None => return usage(),
            },
            "--runtimes-dir" => match args.next() {
                Some(value) => runtimes = PathBuf::from(value),
                None => return usage(),
            },
            "--images-dir" => match args.next() {
                Some(value) => images = PathBuf::from(value),
                None => return usage(),
            },
            "--dbus-dir" => match args.next() {
                Some(value) => dbus = PathBuf::from(value),
                None => return usage(),
            },
            "--socket" => match args.next() {
                Some(value) => socket = PathBuf::from(value),
                None => return usage(),
            },
            "--config" => match args.next() {
                Some(value) => config = PathBuf::from(value),
                None => return usage(),
            },
            "-h" | "--help" => {
                println!(
                    "bdroid-rootd [--home DIR] [--runtimes-dir DIR] [--images-dir DIR] [--socket PATH] [--config PATH]\n\
                     bdroid-rootd admin runtime.install <bundle>\n\
                     bdroid-rootd admin runtime.remove <id>"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("bdroid-rootd: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let allow = match load_allowlist(&config) {
        Ok(allow) => allow,
        Err(e) => {
            eprintln!("bdroid-rootd: cannot read {}: {e}", config.display());
            return ExitCode::FAILURE;
        }
    };
    let runtime = match load_runtime(&config) {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!(
                "bdroid-rootd: cannot read runtime from {}: {e}",
                config.display()
            );
            return ExitCode::FAILURE;
        }
    };
    if allow.is_empty() {
        eprintln!(
            "bdroid-rootd: warning: {} has no allowed uids; every client will be refused",
            config.display()
        );
    }
    let server = RootdServer::with_runtime(home, socket, allow, runtime)
        .with_runtimes_dir(runtimes)
        .with_images_dir(images)
        .with_dbus_dir(dbus);
    eprintln!(
        "bdroid-rootd {} listening on {}",
        env!("CARGO_PKG_VERSION"),
        server.socket().display()
    );
    match server.serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bdroid-rootd: {e}");
            ExitCode::FAILURE
        }
    }
}

fn admin(argv: &[String]) -> ExitCode {
    if !nix::unistd::geteuid().is_root() {
        eprintln!("bdroid-rootd: admin operations require root (pkexec or sudo)");
        return ExitCode::from(3);
    }
    let Some(command) = argv.first() else {
        return admin_usage();
    };
    let mut home = PathBuf::from(DEFAULT_HOME);
    let mut runtimes = PathBuf::from(DEFAULT_RUNTIMES);
    let mut images = PathBuf::from(DEFAULT_IMAGES);
    let mut argument: Option<PathBuf> = None;
    let mut uid: Option<u32> = None;
    let mut launcher = false;
    let mut purge = false;
    let mut dry_run = false;
    let mut quiet_next = false;
    let mut native_gl = None;
    let mut cli: Option<PathBuf> = None;
    let mut dependencies: Vec<String> = Vec::new();
    let mut args = argv.iter().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--home" => match args.next() {
                Some(value) => home = PathBuf::from(value),
                None => return admin_usage(),
            },
            "--runtimes-dir" => match args.next() {
                Some(value) => runtimes = PathBuf::from(value),
                None => return admin_usage(),
            },
            "--images-dir" => match args.next() {
                Some(value) => images = PathBuf::from(value),
                None => return admin_usage(),
            },
            "--uid" => match args.next().and_then(|value| value.parse().ok()) {
                Some(value) => uid = Some(value),
                None => return admin_usage(),
            },
            "--launcher" => launcher = true,
            "--purge" => purge = true,
            "--dry-run" => dry_run = true,
            "--quiet-next" => quiet_next = true,
            "--native-gl" => match args.next().map(String::as_str) {
                Some("on") => native_gl = Some(true),
                Some("off") => native_gl = Some(false),
                _ => return admin_usage(),
            },
            "--cli" => match args.next() {
                Some(value) => cli = Some(PathBuf::from(value)),
                None => return admin_usage(),
            },
            "--dep" => match args.next() {
                Some(value) => dependencies.push(value.clone()),
                None => return admin_usage(),
            },
            value => {
                if argument.is_some() {
                    return admin_usage();
                }
                argument = Some(PathBuf::from(value));
            }
        }
    }
    if (dry_run || !dependencies.is_empty()) && command != "setup" {
        eprintln!("bdroid-rootd: --dry-run and --dep are only valid for setup");
        return admin_usage();
    }
    if launcher && (purge || command != "uninstall") {
        eprintln!("bdroid-rootd: --launcher is only valid for uninstall, without --purge");
        return admin_usage();
    }
    if command == "gpu.switch" {
        let mode = match argument.as_deref().and_then(Path::to_str) {
            Some("nvidia-prolapse") => bdroid_proto::GpuMode::NvidiaProlapse,
            Some("glibc-shim") => bdroid_proto::GpuMode::GlibcShim,
            Some("venus") => bdroid_proto::GpuMode::Venus,
            _ => return admin_usage(),
        };
        return match switch_gpu(&home, &runtimes, &images, mode, native_gl) {
            Ok(actions) => {
                for action in actions {
                    println!("{action}");
                }
                println!("gpu.switch: ok");
                ExitCode::SUCCESS
            }
            Err(SwitchError::Refused(message)) => {
                eprintln!("bdroid-rootd: gpu.switch: {message}");
                ExitCode::from(3)
            }
            Err(SwitchError::Failed(error)) => {
                eprintln!("bdroid-rootd: gpu.switch: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let rootd_binary =
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("/usr/bin/bdroid-rootd"));
    let daemon_binary = rootd_binary
        .parent()
        .map(|parent| parent.join("bdroidd"))
        .unwrap_or_else(|| PathBuf::from("/usr/bin/bdroidd"));
    let setup_paths = SetupPaths {
        data: home.clone(),
        rootd_binary,
        daemon_binary,
        cli_source: cli,
        ..SetupPaths::default()
    };
    if command == "uninstall" && !launcher {
        let _ = std::process::Command::new("systemctl")
            .args(["disable", "--now", "bdroid-rootd.service"])
            .status();
        if let Some(uid) = resolve_uid(uid) {
            let _ = user_systemctl(uid, &["disable", "--now", "bdroidd.service"]);
        }
    }
    let result: Result<Vec<String>, bdroid_core::CoreError> = match command.as_str() {
        "setup" => {
            if let Err(error) = install_dependencies(&dependencies, dry_run) {
                eprintln!("bdroid-rootd: setup: {error}");
                return ExitCode::FAILURE;
            }
            let uid = uid.or_else(|| {
                invoking_uid(
                    std::env::var("PKEXEC_UID").ok().as_deref(),
                    std::env::var("SUDO_UID").ok().as_deref(),
                )
            });
            match uid {
                Some(uid) if dry_run => setup_dry_run(uid, &setup_paths),
                Some(uid) => setup(uid, &setup_paths),
                None => return admin_usage(),
            }
        }
        "uninstall" if launcher => uninstall_launcher(&setup_paths),
        "uninstall" => uninstall(&setup_paths, purge),
        "runtime.install" => {
            let Some(argument) = argument else {
                return admin_usage();
            };
            install_runtime(&argument, &runtimes).map(|()| Vec::new())
        }
        "image.install" => {
            let Some(argument) = argument else {
                return admin_usage();
            };
            install_image(&argument, &images).map(|()| Vec::new())
        }
        "image.remove" => {
            let Some(argument) = argument else {
                return admin_usage();
            };
            let Some(id) = argument.to_str() else {
                return admin_usage();
            };
            remove_image(id, &images, &home).map(|()| Vec::new())
        }
        "runtime.remove" => {
            let Some(argument) = argument else {
                return admin_usage();
            };
            let Some(id) = argument.to_str() else {
                return admin_usage();
            };
            remove_runtime(id, &runtimes, &home).map(|()| Vec::new())
        }
        _ => return admin_usage(),
    };
    match result {
        Ok(actions) => {
            for action in actions {
                println!("{action}");
            }
            if command == "setup" {
                if dry_run {
                    println!("setup: dry-run");
                    return ExitCode::SUCCESS;
                }
                if let Err(error) =
                    activate_rootd(Path::new("systemctl"), "bdroid-rootd.service", 20)
                {
                    eprintln!("bdroid-rootd: setup: {error}");
                    eprintln!("next: systemctl status bdroid-rootd.service");
                    eprintln!("next: journalctl -u bdroid-rootd.service -n 50 --no-pager");
                    eprintln!("setup: failed");
                    return ExitCode::FAILURE;
                }
                println!("activation: bdroid-rootd.service active");
                if let Some(uid) = resolve_uid(uid) {
                    let user = nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(uid))
                        .ok()
                        .flatten();
                    let name = user
                        .as_ref()
                        .map(|user| user.name.as_str())
                        .unwrap_or("<user>");
                    if user_systemctl(uid, &["enable", "--now", "bdroidd.service"]) != Some(true) {
                        eprintln!("bdroid-rootd: setup: bdroidd.service is not active for {name}");
                        let steps = user_daemon_steps(name);
                        eprintln!("next: {}  # run as {name}", steps[0]);
                        eprintln!("next: {}", steps[1]);
                    }
                }
                if !quiet_next {
                    for step in next_steps(&home, &runtimes, &images) {
                        println!("next: {step}");
                    }
                }
            }
            if command == "uninstall" && !launcher {
                let _ = std::process::Command::new("systemctl")
                    .arg("daemon-reload")
                    .status();
            }
            println!("{command}: ok");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("bdroid-rootd: {command}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn resolve_uid(uid: Option<u32>) -> Option<u32> {
    uid.or_else(|| {
        std::env::var("PKEXEC_UID")
            .ok()
            .and_then(|v| v.parse().ok())
    })
    .or_else(|| std::env::var("SUDO_UID").ok().and_then(|v| v.parse().ok()))
}

fn user_systemctl(uid: u32, args: &[&str]) -> Option<bool> {
    let user = nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(uid))
        .ok()
        .flatten()?;
    let runtime = format!("/run/user/{uid}");
    let bus = format!("unix:path={runtime}/bus");
    let status = std::process::Command::new("runuser")
        .args([
            "-u",
            &user.name,
            "--",
            "env",
            &format!("XDG_RUNTIME_DIR={runtime}"),
            &format!("DBUS_SESSION_BUS_ADDRESS={bus}"),
            "systemctl",
            "--user",
        ])
        .args(args)
        .status()
        .ok()?;
    Some(status.success())
}

fn admin_usage() -> ExitCode {
    eprintln!(
        "bdroid-rootd admin runtime.install <bundle> [--runtimes-dir DIR] [--home DIR]\n\
         bdroid-rootd admin runtime.remove <id> [--runtimes-dir DIR] [--home DIR]\n\
         bdroid-rootd admin image.install <bundle> [--images-dir DIR] [--home DIR]\n\
         bdroid-rootd admin image.remove <id> [--images-dir DIR] [--home DIR]\n\
         bdroid-rootd admin gpu.switch nvidia-prolapse|glibc-shim|venus [--native-gl on|off]\n\
         bdroid-rootd admin setup [--uid UID] [--cli PATH] [--dep KEY]... [--dry-run] [--quiet-next]\n\
         bdroid-rootd admin uninstall [--launcher | --purge]"
    );
    ExitCode::from(2)
}

fn usage() -> ExitCode {
    eprintln!("bdroid-rootd [--home DIR] [--runtimes-dir DIR] [--socket PATH] [--config PATH]");
    ExitCode::from(2)
}
