// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid keymap`: per-instance scrcpy-mask profiles in `~/.config/bdroid/keymaps`.

use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use bdroid_core::keymap::KeymapProfile;
use bdroid_core::{InstanceName, ensure_private_dir, keymap_path};
use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum KeymapCommand {
    /// Print the profile path for an instance.
    Path { name: String },
    /// Print a profile as normalized JSON.
    Show { name: String },
    /// Check a profile and report deferred or broken mappings.
    Validate { name: String },
    /// Write an empty profile if the instance has none.
    Init {
        name: String,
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
        KeymapCommand::Path { name } => {
            let path = instance_keymap(&name)?;
            if json {
                println!("{}", serde_json::json!({ "path": path }));
            } else {
                println!("{}", path.display());
            }
        }
        KeymapCommand::Show { name } => {
            let path = instance_keymap(&name)?;
            let profile = KeymapProfile::load(&path)?;
            println!("{}", serde_json::to_string_pretty(&profile)?);
        }
        KeymapCommand::Validate { name } => {
            let path = instance_keymap(&name)?;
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
            width,
            height,
            force,
        } => {
            let path = instance_keymap(&name)?;
            if path.exists() && !force {
                return Err(format!(
                    "{} already exists; pass --force to replace it",
                    path.display()
                )
                .into());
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

fn instance_keymap(name: &str) -> Result<PathBuf, Box<dyn Error>> {
    let name = InstanceName::new(name)?;
    Ok(keymap_path(name.as_str()))
}
