// SPDX-License-Identifier: GPL-3.0-or-later
//! Install the distro packages named by `bdroid setup --install-deps`.

use bdroid_core::CoreError;
use std::process::Command;

/// Dependency keys the CLI may ask for; the package names stay in this file.
const KEYS: [&str; 10] = [
    "lxc",
    "python3",
    "curl",
    "unzip",
    "tar",
    "adb",
    "systemd",
    "iptables",
    "polkit",
    "wl-clipboard",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Manager {
    Pacman,
    Apt,
    Dnf,
}

impl Manager {
    fn detect() -> Option<Self> {
        [
            ("pacman", Self::Pacman),
            ("apt-get", Self::Apt),
            ("dnf", Self::Dnf),
        ]
        .into_iter()
        .find(|(program, _)| command_exists(program))
        .map(|(_, manager)| manager)
    }

    fn package(self, key: &str) -> &'static str {
        match key {
            "lxc" => "lxc",
            "python3" if self == Self::Pacman => "python",
            "python3" => "python3",
            "curl" => "curl",
            "unzip" => "unzip",
            "tar" => "tar",
            "adb" if self == Self::Apt => "adb",
            "adb" => "android-tools",
            "systemd" => "systemd",
            "iptables" if self == Self::Apt => "iptables",
            "iptables" => "iptables-nft",
            "polkit" if self == Self::Apt => "polkitd",
            "polkit" => "polkit",
            "wl-clipboard" => "wl-clipboard",
            _ => unreachable!(),
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::Pacman => "pacman",
            Self::Apt => "apt-get",
            Self::Dnf => "dnf",
        }
    }

    fn args(self, packages: &[String]) -> Vec<String> {
        let flags = match self {
            Self::Pacman => ["-S", "--needed", "--noconfirm"].as_slice(),
            Self::Apt | Self::Dnf => ["install", "-y"].as_slice(),
        };
        let mut args = flags
            .iter()
            .map(|flag| (*flag).to_owned())
            .collect::<Vec<_>>();
        args.extend_from_slice(packages);
        args
    }
}

/// Install `keys`; a repeat with the same package is a no-op for the package manager.
pub fn install_dependencies(keys: &[String], dry_run: bool) -> Result<(), CoreError> {
    if keys.is_empty() {
        return Ok(());
    }
    let manager = Manager::detect().ok_or_else(|| {
        CoreError::Setup(
            "no supported package manager (pacman, apt-get or dnf); install the missing host \
             tools manually and re-run setup"
                .to_owned(),
        )
    })?;
    let packages = plan(manager, keys)?;
    if manager == Manager::Apt {
        run("apt-get", &["update".to_owned()], dry_run)?;
    }
    let (program, args) = (manager.program(), manager.args(&packages));
    run(program, &args, dry_run)
}

fn plan(manager: Manager, keys: &[String]) -> Result<Vec<String>, CoreError> {
    let mut packages = Vec::new();
    for key in keys {
        if !KEYS.contains(&key.as_str()) {
            return Err(CoreError::Setup(format!(
                "unknown dependency `{key}`; the CLI and bdroid-rootd versions differ"
            )));
        }
        let package = manager.package(key);
        if !packages.iter().any(|existing| existing == package) {
            packages.push(package.to_owned());
        }
    }
    Ok(packages)
}

fn run(program: &str, args: &[String], dry_run: bool) -> Result<(), CoreError> {
    let line = format!("{program} {}", args.join(" "));
    if dry_run {
        println!("dry-run: {line}");
        return Ok(());
    }
    println!("dependencies: {line}");
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|error| CoreError::Setup(format!("cannot run {program}: {error}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(CoreError::Setup(format!(
            "{program} exited with {status}; fix the package manager error and re-run setup"
        )))
    }
}

fn command_exists(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

#[cfg(test)]
mod tests {
    use super::{KEYS, Manager, plan};

    #[test]
    fn every_key_maps_to_a_distro_package() {
        for manager in [Manager::Pacman, Manager::Apt, Manager::Dnf] {
            for key in KEYS {
                assert!(!manager.package(key).is_empty(), "{manager:?} {key}");
            }
        }
        assert_eq!(Manager::Pacman.package("python3"), "python");
        assert_eq!(Manager::Pacman.package("adb"), "android-tools");
        assert_eq!(Manager::Apt.package("adb"), "adb");
        assert_eq!(Manager::Apt.package("iptables"), "iptables");
        assert_eq!(Manager::Dnf.package("iptables"), "iptables-nft");
        assert_eq!(Manager::Pacman.package("wl-clipboard"), "wl-clipboard");
    }

    #[test]
    fn repeated_keys_collapse_and_unknown_keys_are_refused() {
        let keys = vec!["lxc".to_owned(), "lxc".to_owned(), "adb".to_owned()];
        assert_eq!(
            plan(Manager::Pacman, &keys).unwrap(),
            ["lxc".to_owned(), "android-tools".to_owned()]
        );
        let error = plan(Manager::Pacman, &["curl; rm".to_owned()]).unwrap_err();
        assert!(error.to_string().contains("unknown dependency"), "{error}");
    }
}
