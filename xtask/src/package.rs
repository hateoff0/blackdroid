// SPDX-License-Identifier: GPL-3.0-or-later
//! `cargo xtask package`: build release binaries and stage a target-host artifact.
//!
//! The artifact carries only compiled binaries and packaging files. The target host runs
//! `install.sh` and then `bdroid setup`; it does not need a Rust or Bun toolchain.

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

/// Launcher icons: `(source under src-tauri/icons, hicolor size)`.
const DESKTOP_ICONS: [(&str, &str); 5] = [
    ("32x32.png", "32x32"),
    ("64x64.png", "64x64"),
    ("128x128.png", "128x128"),
    ("128x128@2x.png", "256x256"),
    ("icon.png", "512x512"),
];

/// Shell icons: `(source under crates/bdroid-shell, hicolor size)`.
const SHELL_ICONS: [(&str, &str); 4] = [
    ("assets/icon-32.png", "32x32"),
    ("assets/icon-64.png", "64x64"),
    ("assets/icon-128.png", "128x128"),
    ("assets/icon-256.png", "256x256"),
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
        sh::run_in(
            Path::new("apps/desktop"),
            "bun",
            &["install", "--frozen-lockfile"],
        )?;
        sh::run_in(Path::new("apps/desktop"), "bun", &["run", "build"])?;
        // Tauri embeds ../dist at compile time and cargo does not track it; drop the
        // launcher so a frontend-only change is re-embedded instead of reused.
        sh::run_in(
            Path::new("apps/desktop"),
            "cargo",
            &[
                "clean",
                "-p",
                "bdroid-desktop",
                "--manifest-path",
                "src-tauri/Cargo.toml",
            ],
        )?;
        sh::run_in(
            Path::new("apps/desktop"),
            "cargo",
            &[
                "build",
                "--release",
                "--locked",
                "--features",
                "custom-protocol",
                "--manifest-path",
                "src-tauri/Cargo.toml",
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
        copy_file(&source, &destination, 0o755)?;
    }
    copy_file("install.sh", &stage.join("install.sh"), 0o755)?;
    copy_file("LICENSE", &stage.join("LICENSE"), 0o644)?;
    copy_file(
        "docs/install.md",
        &stage.join("share/doc/install.md"),
        0o644,
    )?;
    stage_desktop(&stage)?;
    let mut files = Vec::new();
    collect_files(&stage, &stage, &mut files)?;
    files.sort();
    let sums = Command::new("sha256sum")
        .current_dir(&stage)
        .args(&files)
        .output()?;
    if !sums.status.success() {
        return Err(format!("sha256sum exited {}", sums.status).into());
    }
    fs::write(stage.join("SHA256SUMS"), sums.stdout)?;
    let archive = format!("dist/{name}.tar.gz");
    sh::run("tar", &["-czf", &archive, "-C", "dist", &name])?;
    let checksum = Command::new("sha256sum")
        .current_dir("dist")
        .arg(format!("{name}.tar.gz"))
        .output()?;
    if !checksum.status.success() {
        return Err(format!("sha256sum exited {}", checksum.status).into());
    }
    fs::write("dist/SHA256SUMS", checksum.stdout)?;
    println!("package: {}", stage.display());
    println!("archive: {archive}");
    println!("checksums: dist/SHA256SUMS");
    println!("install: tar -xzf {archive} && cd {name} && ./install.sh");
    Ok(())
}

/// The launcher is a separate Cargo workspace; stage its binary and desktop assets.
fn stage_desktop(stage: &Path) -> Result<(), Box<dyn Error>> {
    let desktop = Path::new("apps/desktop/src-tauri");
    copy_file(
        desktop.join("target/release/bdroid-desktop"),
        &stage.join("bin/bdroid-desktop"),
        0o755,
    )?;
    copy_file(
        Path::new("packaging/desktop/dev.bdroid.desktop.desktop"),
        &stage.join("share/applications/dev.bdroid.desktop.desktop"),
        0o644,
    )?;
    copy_file(
        Path::new("packaging/desktop/bdroid-shell.desktop"),
        &stage.join("share/applications/bdroid-shell.desktop"),
        0o644,
    )?;
    for (source, size) in DESKTOP_ICONS {
        copy_file(
            desktop.join("icons").join(source),
            &stage.join(format!(
                "share/icons/hicolor/{size}/apps/dev.bdroid.desktop.png"
            )),
            0o644,
        )?;
    }
    copy_file(
        desktop.join("icons/icon.svg"),
        &stage.join("share/icons/hicolor/scalable/apps/dev.bdroid.desktop.svg"),
        0o644,
    )?;
    for (source, size) in SHELL_ICONS {
        copy_file(
            Path::new("crates/bdroid-shell").join(source),
            &stage.join(format!("share/icons/hicolor/{size}/apps/bdroid-shell.png")),
            0o644,
        )?;
    }
    copy_file(
        Path::new("crates/bdroid-shell/assets/icon.svg"),
        &stage.join("share/icons/hicolor/scalable/apps/bdroid-shell.svg"),
        0o644,
    )?;
    Ok(())
}

/// Collect staged files relative to `root` for `SHA256SUMS`.
fn collect_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<String>,
) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_files(root, &path, files)?;
        } else {
            files.push(path.strip_prefix(root)?.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

fn copy_file(
    source: impl AsRef<Path>,
    destination: &Path,
    mode: u32,
) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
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
