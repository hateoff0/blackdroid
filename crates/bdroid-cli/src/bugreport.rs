// SPDX-License-Identifier: GPL-3.0-or-later
//! Local bug-report bundle: schema, registry, config and bounded log tails.
//!
//! The bundle deliberately does not contact the daemon: it is most useful when the
//! daemon is down. `bdroid doctor --json` remains the companion for live host checks.

use crate::logs::{instance_log_at, rootd_log, tail};
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Lines kept from each log; `bdroid logs` is the way to read more.
const MAX_LINES: usize = 200;

#[derive(Debug, Serialize)]
struct Entry {
    path: String,
    bytes: u64,
    sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    truncated: Option<bool>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Bundle {
    out: PathBuf,
    instances: usize,
    files: Vec<Entry>,
    skipped: Vec<String>,
}

fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn write(
    bundle: &mut Bundle,
    relative: &str,
    bytes: &[u8],
    truncated: Option<bool>,
) -> std::io::Result<()> {
    let path = bundle.out.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, bytes)?;
    bundle.files.push(Entry {
        path: relative.to_owned(),
        bytes: bytes.len() as u64,
        sha256: digest(bytes),
        truncated,
    });
    Ok(())
}

fn write_json(
    bundle: &mut Bundle,
    relative: &str,
    value: &impl Serialize,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    write(bundle, relative, &bytes, None)?;
    Ok(())
}

fn write_log(
    bundle: &mut Bundle,
    relative: &str,
    path: &Path,
    lines: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    match tail(path, lines) {
        Ok((tailed, truncated)) => {
            let mut text = tailed.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            write(bundle, relative, text.as_bytes(), Some(truncated))?;
        }
        Err(_) if !path.exists() => {}
        Err(error) => bundle.skipped.push(format!("{}: {error}", path.display())),
    }
    Ok(())
}

fn collect(
    out: &Path,
    names: &[String],
    home: &Path,
    config: &Path,
    rootd: &Path,
    lines: usize,
) -> Result<Bundle, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out)?;
    let mut bundle = Bundle {
        out: out.to_path_buf(),
        instances: names.len(),
        files: Vec::new(),
        skipped: Vec::new(),
    };
    write_json(&mut bundle, "schema.json", &crate::schema::document())?;
    write_json(
        &mut bundle,
        "instances.json",
        &bdroid_core::list_instances(home)?,
    )?;
    if config.is_file() {
        write(&mut bundle, "config.toml", &std::fs::read(config)?, None)?;
    }
    let mut names: Vec<&String> = names.iter().collect();
    names.sort();
    for name in names {
        for (shell, stream) in [(false, "session"), (true, "shell")] {
            let path = instance_log_at(home, name, shell);
            write_log(
                &mut bundle,
                &format!("logs/{name}-{stream}.log"),
                &path,
                lines,
            )?;
        }
    }
    write_log(&mut bundle, "logs/rootd.log", rootd, lines)?;
    let readme = format!(
        "bdroid bug report\n\
         =================\n\n\
         Local evidence written without contacting the daemon: the CLI schema, the\n\
         instance registry, the user config, and the newest {lines} lines of each\n\
         instance and rootd log. Review every file before sharing: paths, instance\n\
         names and package names can be personal.\n"
    );
    write(&mut bundle, "README.txt", readme.as_bytes(), None)?;
    let manifest = json!({
        "max_lines": lines,
        "instances": bundle.instances,
        "files": &bundle.files,
        "skipped": &bundle.skipped,
    });
    let mut bytes = serde_json::to_vec_pretty(&manifest)?;
    bytes.push(b'\n');
    std::fs::write(out.join("manifest.json"), bytes)?;
    Ok(bundle)
}

pub(crate) fn bugreport(out: &Path, json: bool) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if out.exists() {
        return Err(crate::exists(format!(
            "{} already exists; choose another --out",
            out.display()
        )));
    }
    let home = bdroid_core::home();
    let list = bdroid_core::list_instances(&home)?;
    let names: Vec<String> = list
        .instances
        .iter()
        .map(|instance| instance.name.clone())
        .collect();
    let bundle = collect(
        out,
        &names,
        &home,
        &bdroid_core::config_path(),
        &rootd_log(),
        MAX_LINES,
    )?;
    if json {
        println!("{}", serde_json::to_string_pretty(&bundle)?);
    } else {
        println!(
            "wrote {} files (including manifest.json) to {}",
            bundle.files.len() + 1,
            bundle.out.display()
        );
        for note in &bundle.skipped {
            eprintln!("skipped {note}");
        }
        println!("review every file before sharing; it can contain host paths and names");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{MAX_LINES, collect};
    use std::fs;

    #[test]
    fn collect_writes_schema_logs_and_a_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(home.join("logs")).unwrap();
        fs::write(home.join("logs/gaming-session.log"), "one\ntwo\nthree\n").unwrap();
        let rootd = dir.path().join("rootd.log");
        fs::write(&rootd, "root one\nroot two\n").unwrap();
        let out = dir.path().join("report");
        let bundle = collect(
            &out,
            &["gaming".to_owned()],
            &home,
            &dir.path().join("absent.toml"),
            &rootd,
            2,
        )
        .unwrap();

        assert!(out.join("schema.json").is_file());
        assert!(out.join("instances.json").is_file());
        assert!(out.join("README.txt").is_file());
        assert_eq!(
            fs::read_to_string(out.join("logs/gaming-session.log")).unwrap(),
            "two\nthree\n"
        );
        assert_eq!(
            fs::read_to_string(out.join("logs/rootd.log")).unwrap(),
            "root one\nroot two\n"
        );
        let entry = bundle
            .files
            .iter()
            .find(|entry| entry.path == "logs/gaming-session.log")
            .unwrap();
        assert_eq!(entry.truncated, Some(true));
        assert!(bundle.files.iter().all(|entry| entry.bytes > 0));
        assert_eq!(MAX_LINES, 200);
    }
}
