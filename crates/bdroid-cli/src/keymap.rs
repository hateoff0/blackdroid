// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid keymap`: per-instance and per-app scrcpy-mask profiles in
//! `~/.config/bdroid/keymaps`.

use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use bdroid_core::keymap::KeymapProfile;
use bdroid_core::{InstanceName, ensure_private_dir, keymap_package_path, keymap_path};
use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum KeymapCommand {
    /// Print the profile path for an instance, or for one app.
    Path {
        name: String,
        /// Android package; selects `keymaps/<instance>/<package>.json`.
        #[arg(long)]
        package: Option<String>,
    },
    /// Print a profile as normalized JSON.
    Show {
        name: String,
        #[arg(long)]
        package: Option<String>,
    },
    /// Check a profile and report deferred or broken mappings.
    Validate {
        name: String,
        #[arg(long)]
        package: Option<String>,
    },
    /// Write an empty profile if the instance has none.
    Init {
        name: String,
        #[arg(long)]
        package: Option<String>,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 720)]
        height: u32,
        #[arg(long)]
        force: bool,
    },
}

pub fn run(command: KeymapCommand, json: bool) -> Result<ExitCode, Box<dyn Error>> {
    match command {
        KeymapCommand::Path { name, package } => {
            let path = profile_path(&name, package.as_deref())?;
            if json {
                println!("{}", serde_json::json!({ "path": path }));
            } else {
                println!("{}", path.display());
            }
        }
        KeymapCommand::Show { name, package } => {
            let path = profile_path(&name, package.as_deref())?;
            let profile = KeymapProfile::load(&path)?;
            println!("{}", serde_json::to_string_pretty(&profile)?);
        }
        KeymapCommand::Validate { name, package } => {
            let path = profile_path(&name, package.as_deref())?;
            let profile = KeymapProfile::load(&path)?;
            let diagnostics = profile
                .diagnostics()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "path": path,
                        "ok": true,
                        "mappings": profile.mappings.len(),
                        "warnings": diagnostics,
                    })
                );
            } else {
                for warning in &diagnostics {
                    eprintln!("warning: {warning}");
                }
                println!(
                    "{}: ok ({} mappings, {} warnings)",
                    path.display(),
                    profile.mappings.len(),
                    diagnostics.len()
                );
            }
        }
        KeymapCommand::Init {
            name,
            package,
            width,
            height,
            force,
        } => {
            let path = profile_path(&name, package.as_deref())?;
            if path.exists() && !force {
                return Err(crate::refused(format!(
                    "{} already exists; pass --force to replace it",
                    path.display()
                )));
            }
            if let Some(parent) = path.parent() {
                ensure_private_dir(parent)?;
            }
            let profile = KeymapProfile::empty(width, height);
            let mut text = serde_json::to_string_pretty(&profile)?;
            text.push('\n');
            let temporary = path.with_extension("json.tmp");
            fs::write(&temporary, text)?;
            fs::rename(&temporary, &path)?;
            if json {
                println!("{}", serde_json::json!({ "path": path }));
            } else {
                println!("{}", path.display());
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn profile_path(name: &str, package: Option<&str>) -> Result<PathBuf, Box<dyn Error>> {
    let name = InstanceName::new(name)?;
    match package {
        None => Ok(keymap_path(name.as_str())),
        Some(package) => match keymap_package_path(name.as_str(), package) {
            Some(path) => Ok(path),
            None => Err(crate::invalid(format!("invalid package name: {package}"))),
        },
    }
}
