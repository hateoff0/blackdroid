// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask package`: build release binaries and stage a target-host artifact.
//!
//! The artifact carries only compiled binaries and packaging files. The target host runs
//! `install.sh` and then `bdroid setup`; it does not need a Rust toolchain.

use crate::sh::{self, TaskResult};
use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

const BINARIES: [&str; 5] = [
    "bdroid",
    "bdroidd",
    "bdroid-rootd",
    "bdroid-shell",
    "bdroid-pointer",
];

pub fn run(args: &[String]) -> TaskResult {
    let mut build = true;
    for arg in args {
        match arg.as_str() {
            "--skip-build" => build = false,
            other => return Err(format!("unknown package argument `{other}`").into()),
        }
    }
    if build {
        sh::run(
            "cargo",
            &[
                "build",
                "--release",
                "--locked",
                "-p",
                "bdroid-cli",
                "-p",
                "bdroid-rootd",
                "-p",
                "bdroidd",
                "-p",
                "bdroid-shell",
                "-p",
                "bdroid-pointer",
            ],
        )?;
    }
    let version = env!("CARGO_PKG_VERSION");
    let target = host_triple()?;
    let name = format!("bdroid-{version}-{target}");
    let stage = Path::new("dist").join(&name);
    if stage.exists() {
        fs::remove_dir_all(&stage)?;
    }
    fs::create_dir_all(stage.join("bin"))?;
    fs::create_dir_all(stage.join("share/doc"))?;
    fs::write(stage.join("VERSION"), format!("{version}\n"))?;
    fs::write(stage.join("TARGET"), format!("{target}\n"))?;
    for binary in BINARIES {
        let source = Path::new("target/release").join(binary);
        let destination = stage.join("bin").join(binary);
        fs::copy(&source, &destination)?;
        fs::set_permissions(&destination, fs::Permissions::from_mode(0o755))?;
    }
    copy_file("install.sh", &stage.join("install.sh"), 0o755)?;
    copy_file("LICENSE", &stage.join("LICENSE"), 0o644)?;
    copy_file(
        "docs/install.md",
        &stage.join("share/doc/install.md"),
        0o644,
    )?;
    let files = [
        "LICENSE",
        "VERSION",
        "TARGET",
        "bin/bdroid",
        "bin/bdroidd",
        "bin/bdroid-rootd",
        "bin/bdroid-shell",
        "bin/bdroid-pointer",
        "install.sh",
        "share/doc/install.md",
    ];
    let sums = Command::new("sha256sum")
        .current_dir(&stage)
        .args(files)
        .output()?;
    if !sums.status.success() {
        return Err(format!("sha256sum exited {}", sums.status).into());
    }
    fs::write(stage.join("SHA256SUMS"), sums.stdout)?;
    let archive = format!("dist/{name}.tar.gz");
    sh::run("tar", &["-czf", &archive, "-C", "dist", &name])?;
    println!("package: {}", stage.display());
    println!("archive: {archive}");
    println!("install: tar -xzf {archive} && cd {name} && ./install.sh");
    Ok(())
}

fn copy_file(source: &str, destination: &Path, mode: u32) -> Result<(), Box<dyn Error>> {
    fs::copy(source, destination)?;
    fs::set_permissions(destination, fs::Permissions::from_mode(mode))?;
    Ok(())
}

fn host_triple() -> Result<String, Box<dyn Error>> {
    let text = sh::capture("rustc", &["-vV"])?;
    text.lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        .ok_or_else(|| "rustc -vV has no host line".into())
}
